/**
 * Qoder 平台功能插件分区。
 *
 * 从旧 Qoder 设置页（main）按目的地拆出：
 * - 自动化：自动签到排程 + 最近一次本地台账、令牌保活排程；
 * - 配置与接入：本地来源检测、CN / Global 分区出站代理；
 * - 扩展：插件管理。
 */

import { useEffect, useState } from "react";
import { ArrowRight, Globe, MonitorSmartphone, ShieldAlert } from "lucide-react";
import { Link } from "react-router-dom";
import { toast } from "sonner";

import { QoderLocalSourceRow } from "@/components/qoder/qoder-local-source-row";
import { TimesEditor } from "@/components/schedule-times-editor";
import { SettingsFieldRow, SettingsGroup } from "@/components/settings-primitives";
import { PluginSection } from "@/components/settings/plugin-section";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Skeleton } from "@/components/ui/skeleton";
import { Switch } from "@/components/ui/switch";
import * as api from "@/lib/api";
import type { QoderLocalSourcesView, QoderWebProxyConfig } from "@/lib/api";
import { useT } from "@/lib/i18n";
import { scopeOf } from "@/lib/scope";
import {
  loadScheduleConfig,
  saveSchedulePatch,
  SCHEDULE_CONFIG_KEY,
} from "@/lib/schedule-config";
import type { ScheduleConfig } from "@/lib/types";
import { useCachedResource } from "@/lib/use-cached-resource";
import { useScope } from "@/lib/use-scope";
import type { TranslationKey } from "@/locales/zh";

/** 自动化 › 计划任务：Qoder 自动签到 + 令牌保活排程与自动签到台账。 */
export function QoderScheduleSection() {
  const t = useT();
  const [region] = useScope("qoder");
  const scope = scopeOf("qoder", region);

  const { data: schedule, patch: patchSchedule } = useCachedResource<ScheduleConfig>(
    SCHEDULE_CONFIG_KEY,
    loadScheduleConfig,
  );
  const [scheduleSaving, setScheduleSaving] = useState(false);
  const [autoLog, setAutoLog] = useState<api.QoderCheckinLogView | null>(null);

  useEffect(() => {
    let cancelled = false;
    api
      .qoderCheckinLogs(scope)
      .then((view) => {
        if (!cancelled) setAutoLog(view);
      })
      .catch(() => {
        /* 台账是诊断信息，读不到不阻塞排程编辑。 */
      });
    return () => {
      cancelled = true;
    };
  }, [scope]);

  async function saveSchedule(next: Partial<ScheduleConfig>, failureKey: TranslationKey) {
    if (!schedule || scheduleSaving) return;
    const previous = schedule;
    setScheduleSaving(true);
    patchSchedule((prev) => ({ ...prev, ...next }));
    try {
      const saved = await saveSchedulePatch(previous, next);
      patchSchedule(() => saved);
    } catch (error) {
      patchSchedule(() => previous);
      toast.error(t(failureKey), { description: api.asError(error) });
    } finally {
      setScheduleSaving(false);
    }
  }

  const lastRun = autoLog?.entries?.[0] ?? null;
  const lastRunError = lastRun?.accounts.find((row) => row.error)?.error ?? "";
  const clockOf = (ms: number) =>
    new Date(ms).toLocaleString(undefined, {
      month: "2-digit",
      day: "2-digit",
      hour: "2-digit",
      minute: "2-digit",
    });

  return (
    <>
      <SettingsGroup id="qoder-settings-auto-checkin" title={t("qoder.page.settings.schedule.checkinGroup")}>
        <CardContent className="space-y-0 p-0">
          <SettingsFieldRow
            label={t("qoder.page.settings.schedule.checkinEnable")}
            description={t("qoder.page.settings.schedule.checkinDesc")}
          >
            <Switch
              checked={schedule?.qoder_checkin_enabled ?? false}
              disabled={!schedule || scheduleSaving}
              onCheckedChange={(checked) =>
                void saveSchedule({ qoder_checkin_enabled: checked }, "qoder.page.settings.schedule.saveFailed")
              }
              aria-label={t("qoder.page.settings.schedule.checkinEnable")}
            />
          </SettingsFieldRow>
          <SettingsFieldRow
            label={t("qoder.page.settings.schedule.checkinTimesLabel")}
            description={t("qoder.page.settings.schedule.checkinTimesDesc")}
            htmlFor="qoder-checkin-time"
          >
            <TimesEditor
              id="qoder-checkin-time"
              times={schedule?.qoder_checkin_times ?? []}
              jitter={schedule?.qoder_checkin_jitter_minutes ?? 0}
              disabled={!schedule || scheduleSaving}
              onChange={(times) =>
                void saveSchedule({ qoder_checkin_times: times }, "qoder.page.settings.schedule.saveFailed")
              }
              onJitterChange={(minutes) =>
                void saveSchedule(
                  { qoder_checkin_jitter_minutes: minutes },
                  "qoder.page.settings.schedule.saveFailed",
                )
              }
            />
          </SettingsFieldRow>
          <div className="border-t px-4 py-3 text-[11.5px] leading-relaxed text-muted-foreground">
            {lastRun ? (
              <>
                <div>
                  {t("qoder.page.settings.schedule.autoLogSummary", {
                    at: lastRun.at,
                    ok: lastRun.okCount,
                    total: lastRun.total,
                    earned: lastRun.earned,
                  })}
                </div>
                {lastRunError ? <div className="mt-0.5 text-destructive">{lastRunError}</div> : null}
                {lastRun.retryAtMs ? (
                  <div className="mt-0.5">
                    {t("qoder.page.settings.schedule.autoLogPending", {
                      at: clockOf(lastRun.retryAtMs),
                    })}
                  </div>
                ) : null}
              </>
            ) : (
              <div>{t("qoder.page.settings.schedule.autoLogNever")}</div>
            )}
          </div>
        </CardContent>
      </SettingsGroup>

      <SettingsGroup id="qoder-settings-keepalive" title={t("qoder.page.settings.schedule.keepaliveGroup")}>
        <CardContent className="space-y-0 p-0">
          <SettingsFieldRow
            label={t("qoder.page.settings.schedule.keepaliveEnable")}
            description={t("qoder.page.settings.schedule.keepaliveDesc")}
          >
            <Switch
              checked={schedule?.qoder_keepalive_enabled ?? false}
              disabled={!schedule || scheduleSaving}
              onCheckedChange={(checked) =>
                void saveSchedule(
                  { qoder_keepalive_enabled: checked },
                  "qoder.page.settings.schedule.saveFailed",
                )
              }
              aria-label={t("qoder.page.settings.schedule.keepaliveEnable")}
            />
          </SettingsFieldRow>
          <SettingsFieldRow
            label={t("qoder.page.settings.schedule.keepaliveTimesLabel")}
            description={t("qoder.page.settings.schedule.keepaliveTimesDesc")}
            htmlFor="qoder-keepalive-time"
          >
            <TimesEditor
              id="qoder-keepalive-time"
              times={schedule?.qoder_keepalive_times ?? []}
              jitter={schedule?.qoder_keepalive_jitter_minutes ?? 0}
              disabled={!schedule || scheduleSaving}
              onChange={(times) =>
                void saveSchedule(
                  { qoder_keepalive_times: times },
                  "qoder.page.settings.schedule.saveFailed",
                )
              }
              onJitterChange={(minutes) =>
                void saveSchedule(
                  { qoder_keepalive_jitter_minutes: minutes },
                  "qoder.page.settings.schedule.saveFailed",
                )
              }
            />
          </SettingsFieldRow>
        </CardContent>
      </SettingsGroup>
    </>
  );
}

/** 配置与接入 › 账号与登录：只给一个真实可达的账号页入口，不复制账号表单。 */
export function QoderAccountSection() {
  const t = useT();
  const [region] = useScope("qoder");

  return (
    <Card className="gap-0 py-0">
      <CardHeader className="flex-row items-center gap-4 px-4 py-3.5">
        <ShieldAlert className="size-4 shrink-0 text-muted-foreground" />
        <div className="min-w-0 grow">
          <CardTitle className="text-[13px] font-[550]">
            {t("qoder.page.settings.account.title")}
          </CardTitle>
          <CardDescription className="mt-0.5 text-[11.5px]">
            {t("qoder.page.settings.account.description")}
          </CardDescription>
        </div>
        <Button asChild size="sm" variant="outline" className="h-7 shrink-0">
          <Link to={`/qoder/accounts?region=${region}`}>
            {t("qoder.page.settings.account.action")}
            <ArrowRight className="size-3.5" />
          </Link>
        </Button>
      </CardHeader>
    </Card>
  );
}

/** 配置与接入 › 本地来源检测（Qoder 本机凭据四态）。 */
export function QoderClientSection() {
  const t = useT();
  const [region] = useScope("qoder");
  const scope = scopeOf("qoder", region);
  const [sources, setSources] = useState<QoderLocalSourcesView | null>(null);
  const [error, setError] = useState("");

  useEffect(() => {
    let cancelled = false;
    setError("");
    api
      .getQoderLocalSources(scope)
      .then((view) => {
        if (!cancelled) setSources(view);
      })
      .catch((err) => {
        if (!cancelled) setError(api.asError(err));
      });
    return () => {
      cancelled = true;
    };
  }, [scope]);

  return (
    <Card className="gap-0 py-0">
      <div className="flex flex-wrap items-start gap-3 px-4 py-3.5">
        <MonitorSmartphone className="mt-0.5 size-4 shrink-0 text-muted-foreground" />
        <div className="min-w-0 grow">
          <div className="text-[13px] font-[550]">{t("qoder.page.settings.section.client")}</div>
          <div className="mt-0.5 text-[11.5px] text-muted-foreground">
            {t("qoder.page.settings.client.description")}
          </div>
        </div>
      </div>
      {error ? (
        <div className="flex items-start gap-2.5 border-t px-4 py-3 text-[12px] text-destructive">
          <ShieldAlert className="mt-0.5 size-4 shrink-0" />
          <div className="min-w-0">{t("qoder.page.settings.client.error", { error })}</div>
        </div>
      ) : sources ? (
        <div className="border-t">
          {sources.sources.map((source) => (
            <QoderLocalSourceRow key={source.kind} source={source} />
          ))}
        </div>
      ) : (
        <div className="space-y-2 border-t px-4 py-3">
          <Skeleton className="h-3 w-40" />
          <Skeleton className="h-3 w-64" />
        </div>
      )}
    </Card>
  );
}

/** 配置与接入 › 网络（CN / Global 分区出站代理，留空 = 直连）。 */
export function QoderNetworkSection() {
  const t = useT();
  const [proxy, setProxy] = useState<QoderWebProxyConfig | null>(null);
  const [proxyDraft, setProxyDraft] = useState<QoderWebProxyConfig>({ cn: "", global: "" });
  const [proxySaving, setProxySaving] = useState(false);

  useEffect(() => {
    let cancelled = false;
    api
      .qoderWebProxyGet()
      .then((config) => {
        if (cancelled) return;
        setProxy(config);
        setProxyDraft(config);
      })
      .catch(() => {
        /* 读不到保持空草稿，保存时由后端给出形状校验错误。 */
      });
    return () => {
      cancelled = true;
    };
  }, []);

  async function saveProxy() {
    if (proxySaving) return;
    const previous = proxy;
    setProxySaving(true);
    try {
      const saved = await api.qoderWebProxySet(proxyDraft);
      setProxy(saved.config);
      setProxyDraft(saved.config);
      toast.success(t("qoder.page.settings.proxy.saved"));
    } catch (error) {
      if (previous) setProxyDraft(previous);
      toast.error(t("qoder.page.settings.proxy.saveFailed"), { description: api.asError(error) });
    } finally {
      setProxySaving(false);
    }
  }

  return (
    <SettingsGroup id="qoder-settings-proxy" title={t("qoder.page.settings.proxy.group")}>
      <CardContent className="space-y-0 p-0">
        <SettingsFieldRow
          label={t("qoder.page.settings.proxy.cn")}
          description={t("qoder.page.settings.proxy.cnHint")}
          htmlFor="qoder-proxy-cn"
        >
          <Input
            id="qoder-proxy-cn"
            value={proxyDraft.cn}
            placeholder="http://127.0.0.1:7890"
            className="h-8 w-64 font-mono text-[12px]"
            onChange={(event) => setProxyDraft((prev) => ({ ...prev, cn: event.target.value }))}
          />
        </SettingsFieldRow>
        <SettingsFieldRow
          label={t("qoder.page.settings.proxy.global")}
          description={t("qoder.page.settings.proxy.globalHint")}
          htmlFor="qoder-proxy-global"
        >
          <Input
            id="qoder-proxy-global"
            value={proxyDraft.global}
            placeholder="http://127.0.0.1:7890"
            className="h-8 w-64 font-mono text-[12px]"
            onChange={(event) => setProxyDraft((prev) => ({ ...prev, global: event.target.value }))}
          />
        </SettingsFieldRow>
        <div className="flex items-center justify-between gap-3 border-t px-4 py-3">
          <p className="min-w-0 text-[11.5px] leading-relaxed text-muted-foreground">
            {t("qoder.page.settings.proxy.note")}
          </p>
          <Button
            type="button"
            size="sm"
            className="h-7 shrink-0"
            disabled={proxySaving || !proxy}
            onClick={() => void saveProxy()}
          >
            <Globe className="size-3.5" />
            {proxySaving
              ? t("qoder.page.settings.proxy.saving")
              : t("qoder.page.settings.proxy.save")}
          </Button>
        </div>
      </CardContent>
    </SettingsGroup>
  );
}

/** 扩展 › 插件管理（全局目录，由 Qoder 平台插件贡献同一视图）。 */
export function QoderPluginsSection() {
  return <PluginSection />;
}