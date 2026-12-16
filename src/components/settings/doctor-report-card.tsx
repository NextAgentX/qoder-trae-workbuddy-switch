/**
 * 「诊断体检」卡片（设置 → 诊断分区，A1 / #305）。
 *
 * 回答「本机这套环境现在能不能正常工作」：逐条展示 doctor 体检项的结论
 * （ok / warn / fail / skip）、证据与下一步。只读本地体检结果，不触发上游请求。
 *
 * ## 诚实边界
 *
 * - `skip` 不是「没问题」，而是该项未运行 / 不适用；界面须如实呈现，不计入健康。
 * - 体检报告由后端 `build_doctor_report` 生成，产出已过凭据红线（无 token / sk- 明文）。
 */

import { useCallback, useEffect, useState } from "react";
import { AlertTriangle, CheckCircle2, Loader2, MinusCircle, RefreshCw, ShieldCheck, XCircle } from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { CardContent } from "@/components/ui/card";
import { SettingsGroup } from "@/components/settings-primitives";
import * as api from "@/lib/api";
import { useT } from "@/lib/i18n";
import type { DoctorCheckItem, DoctorReport } from "@/lib/types";

type Status = DoctorCheckItem["status"];

function statusMeta(status: Status, t: ReturnType<typeof useT>) {
  switch (status) {
    case "ok":
      return { label: t("settings.doctor.statusOk"), icon: CheckCircle2, tone: "text-emerald-600" };
    case "warn":
      return { label: t("settings.doctor.statusWarn"), icon: AlertTriangle, tone: "text-amber-600" };
    case "fail":
      return { label: t("settings.doctor.statusFail"), icon: XCircle, tone: "text-destructive" };
    case "skip":
      return { label: t("settings.doctor.statusSkip"), icon: MinusCircle, tone: "text-muted-foreground" };
  }
}

export function DoctorReportCard() {
  const t = useT();
  const [report, setReport] = useState<DoctorReport | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      const next = await api.doctorReport();
      setReport(next);
    } catch (e) {
      setError(api.asError(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const items = report?.items ?? [];
  const summary = report?.summary;

  return (
    <SettingsGroup id="settings-doctor" title={t("settings.doctor.groupTitle")}>
      <CardContent className="space-y-0 p-0">
        <p className="border-b border-border/60 bg-muted/25 px-4 py-3 text-xs leading-5 text-muted-foreground">
          {t("settings.doctor.intro")}
        </p>

        <div className="space-y-3 p-4 sm:p-5">
          <div className="flex flex-wrap items-center gap-2">
            <Button type="button" size="sm" variant="outline" disabled={loading} onClick={() => void load()}>
              {loading ? <Loader2 className="size-3.5 animate-spin" /> : <RefreshCw className="size-3.5" />}
              {t("settings.doctor.refresh")}
            </Button>
            {summary && (
              <span className="text-xs text-muted-foreground">
                {t("settings.doctor.summary", {
                  ok: String(summary.ok),
                  warn: String(summary.warn),
                  fail: String(summary.fail),
                  skip: String(summary.skip),
                })}
              </span>
            )}
          </div>

          {error && (
            <div className="flex items-start gap-2 rounded-lg border border-destructive/30 bg-destructive/5 px-3 py-2 text-xs text-destructive">
              <AlertTriangle className="mt-0.5 size-3.5 shrink-0" />
              <span>{error}</span>
            </div>
          )}

          {loading && !report ? (
            <div className="flex items-center gap-2 py-6 text-sm text-muted-foreground">
              <Loader2 className="size-4 animate-spin" />
              {t("settings.doctor.loading")}
            </div>
          ) : items.length === 0 ? (
            <div className="flex items-center gap-2 rounded-lg border border-border/60 px-3 py-6 text-sm text-muted-foreground">
              <ShieldCheck className="size-4" />
              {t("settings.doctor.empty")}
            </div>
          ) : (
            <ul className="space-y-2">
              {items.map((item) => {
                const meta = statusMeta(item.status, t);
                const Icon = meta.icon;
                return (
                  <li
                    key={item.id}
                    className="rounded-lg border border-border/60 px-3 py-2.5"
                    data-doctor-status={item.status}
                  >
                    <div className="flex items-center gap-2">
                      <Icon className={`size-4 shrink-0 ${meta.tone}`} />
                      <span className="font-[550] text-sm">{item.title}</span>
                      <Badge variant="outline" className={meta.tone}>
                        {meta.label}
                      </Badge>
                    </div>
                    {item.evidence && (
                      <p className="mt-1.5 text-xs leading-5 text-muted-foreground">{item.evidence}</p>
                    )}
                    {item.nextAction && (
                      <p className="mt-1 text-xs leading-5 text-amber-700 dark:text-amber-300">
                        {t("settings.doctor.nextAction", { action: item.nextAction })}
                      </p>
                    )}
                  </li>
                );
              })}
            </ul>
          )}
        </div>
      </CardContent>
    </SettingsGroup>
  );
}
