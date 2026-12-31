/**
 * 「出口 IP 诊断」卡片（设置 → 诊断分区，移植 cc-switch `IpDiagnostics.tsx`）。
 *
 * 回答「本机此刻对外看起来是什么 IP / 在哪里」：并发询问两个公共回显地址
 * （icanhazip.com / ipify.org），再按观测到的 IP 反查归属地 / ISP / ASN。
 *
 * ## 诚实边界
 *
 * - **仅在用户显式点击时联网**，没有任何自动轮询 / 挂载即请求（默认 0 出站）；
 * - 两个样本一致只能说明这两条请求走了同一个出口，**不能证明其它流量已隔离**；
 * - 缺失字段显示「未知」，不臆造；归属地查询失败单独报告，不把失败伪装成空值。
 */

import { useState } from "react";
import { AlertTriangle, CheckCircle2, Loader2, RefreshCw, ShieldCheck } from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { CardContent } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { SettingsGroup } from "@/components/settings-primitives";
import * as api from "@/lib/api";
import { useT } from "@/lib/i18n";
import type { ExitIpError, ExitIpReport } from "@/lib/types";

type Translator = ReturnType<typeof useT>;

function errorLabel(code: ExitIpError | string | null | undefined, t: Translator): string {
  switch (code) {
    case "network":
      return t("settings.exitIp.errorNetwork");
    case "http":
      return t("settings.exitIp.errorHttp");
    case "invalidResponse":
      return t("settings.exitIp.errorInvalidResponse");
    case "unavailable":
      return t("settings.exitIp.errorUnavailable");
    default:
      return t("settings.exitIp.errorUnknown");
  }
}

export function ExitIpCard() {
  const t = useT();
  const [proxyUrl, setProxyUrl] = useState("");
  const [allowedInput, setAllowedInput] = useState("");
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<{ report: ExitIpReport; checkedAt: string } | null>(null);
  const [error, setError] = useState<string | null>(null);

  const run = async () => {
    setBusy(true);
    setResult(null);
    setError(null);
    try {
      const allowedWays = allowedInput
        .split(/[\s,，]+/)
        .map((item) => item.trim())
        .filter(Boolean);
      const report = await api.diagnoseExitIp(proxyUrl.trim(), allowedWays);
      setResult({ report, checkedAt: new Date().toLocaleString() });
    } catch (e) {
      const message = api.asError(e);
      // 桌面端直接回 `invalidProxy`；webui 错误信封会渲染成 `[misc.bad_request] invalidProxy`。
      setError(
        message.includes("invalidProxy")
          ? t("settings.exitIp.invalidProxy")
          : message || t("settings.exitIp.failed"),
      );
    } finally {
      setBusy(false);
    }
  };

  const report = result?.report;
  const location = report?.location;
  const observedIps = report?.samples.flatMap((sample) => (sample.ip ? [sample.ip] : [])) ?? [];
  const consistency =
    observedIps.length < 2
      ? "incomplete"
      : new Set(observedIps).size === 1
        ? "consistent"
        : "different";
  const locationFields: [string, string | number | null | undefined][] = location
    ? [
        [t("settings.exitIp.fieldIp"), location.ip],
        [t("settings.exitIp.fieldCountry"), location.country],
        [t("settings.exitIp.fieldRegion"), location.region],
        [t("settings.exitIp.fieldCity"), location.city],
        [t("settings.exitIp.fieldAsn"), location.connection?.asn != null ? `AS${location.connection.asn}` : null],
        [t("settings.exitIp.fieldIsp"), location.connection?.isp],
        [t("settings.exitIp.fieldOrg"), location.connection?.org],
        [t("settings.exitIp.fieldTimezone"), location.timezone?.id],
        [t("settings.exitIp.fieldUtcOffset"), location.timezone?.utc],
      ]
    : [];
  const fields: [string, string | number | null | undefined][] = [
    ...locationFields,
    [t("settings.exitIp.fieldLocalTimezone"), Intl.DateTimeFormat().resolvedOptions().timeZone],
  ];
  const unknown = t("settings.exitIp.unknown");

  return (
    <SettingsGroup id="settings-exit-ip" title={t("settings.exitIp.groupTitle")}>
      <CardContent className="space-y-0 p-0">
        <p className="border-b border-border/60 bg-muted/25 px-4 py-3 text-xs leading-5 text-muted-foreground">
          {t("settings.exitIp.intro")}
        </p>

        <div className="space-y-3 p-4 sm:p-5">
          <div className="space-y-1.5">
            <label htmlFor="exit-ip-proxy" className="text-xs font-[550] text-foreground">
              {t("settings.exitIp.proxyLabel")}
            </label>
            <Input
              id="exit-ip-proxy"
              type="password"
              autoComplete="off"
              spellCheck={false}
              placeholder={t("settings.exitIp.proxyPlaceholder")}
              value={proxyUrl}
              onChange={(event) => setProxyUrl(event.target.value)}
            />
            <p className="text-xs leading-5 text-muted-foreground">{t("settings.exitIp.proxyHint")}</p>
          </div>

          <div className="space-y-1.5">
            <label htmlFor="exit-ip-allowed-ways" className="text-xs font-[550] text-foreground">
              {t("settings.exitIp.egressLabel")}
            </label>
            <Input
              id="exit-ip-allowed-ways"
              type="text"
              autoComplete="off"
              spellCheck={false}
              placeholder="US, JP, 203.0.113.0/24"
              value={allowedInput}
              onChange={(event) => setAllowedInput(event.target.value)}
            />
            <p className="text-xs leading-5 text-muted-foreground">{t("settings.exitIp.egressHint")}</p>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            <Button type="button" size="sm" variant="outline" disabled={busy} onClick={() => void run()}>
              {busy ? <Loader2 className="size-3.5 animate-spin" /> : <RefreshCw className="size-3.5" />}
              {t(busy ? "settings.exitIp.running" : "settings.exitIp.run")}
            </Button>
            <span className="text-xs text-muted-foreground">{t("settings.exitIp.privacy")}</span>
          </div>

          {error && (
            <div className="flex items-start gap-2 rounded-lg border border-destructive/30 bg-destructive/5 px-3 py-2 text-xs text-destructive" role="alert">
              <AlertTriangle className="mt-0.5 size-3.5 shrink-0" />
              <span>{error}</span>
            </div>
          )}

          {result && report && (
            <div className="space-y-3" aria-live="polite">
              <p className="text-xs text-muted-foreground">
                {t("settings.exitIp.checkedAt", { time: result.checkedAt })}
              </p>

              <ul className="space-y-2">
                {report.samples.map((sample) => (
                  <li
                    key={sample.source}
                    className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-border/60 px-3 py-2 text-xs"
                  >
                    <span className="text-muted-foreground">{sample.source}</span>
                    <span className="break-all font-mono">
                      {sample.ip ? (
                        <>
                          {sample.ip}
                          <span className="text-muted-foreground"> · {sample.latencyMs} ms</span>
                        </>
                      ) : (
                        <span className="text-destructive">{errorLabel(sample.error, t)}</span>
                      )}
                    </span>
                  </li>
                ))}
              </ul>

              <div className="flex items-start gap-2 text-xs leading-5">
                {consistency === "consistent" ? (
                  <CheckCircle2 className="mt-0.5 size-3.5 shrink-0 text-emerald-600" />
                ) : (
                  <AlertTriangle
                    className={`mt-0.5 size-3.5 shrink-0 ${consistency === "different" ? "text-amber-600" : "text-muted-foreground"}`}
                  />
                )}
                <span className="text-muted-foreground">
                  {t(
                    consistency === "consistent"
                      ? "settings.exitIp.consistencySame"
                      : consistency === "different"
                        ? "settings.exitIp.consistencyDifferent"
                        : "settings.exitIp.consistencyIncomplete",
                  )}
                </span>
              </div>
              <p className="text-xs leading-5 text-muted-foreground">{t("settings.exitIp.isolationNote")}</p>

              {report.egress && (
                <div
                  className={`flex items-start gap-2 rounded-lg border px-3 py-2 text-xs ${
                    report.egress.state === "ok"
                      ? "border-emerald-500/30 bg-emerald-500/5 text-emerald-700 dark:text-emerald-300"
                      : report.egress.state === "unsupported"
                        ? "border-amber-500/30 bg-amber-500/5 text-amber-700 dark:text-amber-300"
                        : "border-border/60 bg-muted/25 text-muted-foreground"
                  }`}
                  data-role="exit-ip-egress"
                  role="status"
                >
                  {report.egress.state === "ok" ? (
                    <CheckCircle2 className="mt-0.5 size-3.5 shrink-0" />
                  ) : (
                    <AlertTriangle className="mt-0.5 size-3.5 shrink-0" />
                  )}
                  <span>
                    {t(
                      report.egress.state === "ok"
                        ? report.egress.mine
                          ? "settings.exitIp.egressOkMine"
                          : "settings.exitIp.egressOk"
                        : report.egress.state === "unsupported"
                          ? report.egress.mine
                            ? "settings.exitIp.egressUnsupportedMine"
                            : "settings.exitIp.egressUnsupported"
                          : "settings.exitIp.egressUnknown",
                    )}
                    {report.egress.loc
                      ? ` · ${t("settings.exitIp.egressLoc", { loc: report.egress.loc })}`
                      : ""}
                    {report.egress.error ? ` · ${errorLabel(report.egress.error, t)}` : ""}
                  </span>
                </div>
              )}

              {report.locationError && (
                <div className="flex items-start gap-2 rounded-lg border border-amber-500/30 bg-amber-500/5 px-3 py-2 text-xs text-amber-700 dark:text-amber-300" role="status">
                  <AlertTriangle className="mt-0.5 size-3.5 shrink-0" />
                  <span>{t("settings.exitIp.locationError", { reason: errorLabel(report.locationError, t) })}</span>
                </div>
              )}

              <dl className="space-y-2 rounded-lg border border-border/60 px-3 py-2.5 text-xs">
                {fields.map(([name, value]) => (
                  <div key={name} className="flex flex-wrap justify-between gap-2">
                    <dt className="text-muted-foreground">{name}</dt>
                    <dd className="break-all">{value || unknown}</dd>
                  </div>
                ))}
              </dl>

              {!report.location && !report.locationError && (
                <div className="flex items-start gap-2 text-xs leading-5 text-muted-foreground">
                  <ShieldCheck className="mt-0.5 size-3.5 shrink-0" />
                  <span>{t("settings.exitIp.noObservedIp")}</span>
                </div>
              )}

              {location && (
                <Badge variant="outline" className="text-muted-foreground">
                  {t("settings.exitIp.locationSource")}
                </Badge>
              )}
            </div>
          )}
        </div>
      </CardContent>
    </SettingsGroup>
  );
}
