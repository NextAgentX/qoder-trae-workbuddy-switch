import { useCallback, useEffect, useState } from "react";
import {
  AlertTriangle,
  Copy,
  Download,
  ExternalLink,
  FileText,
  HardDriveDownload,
  HardDriveUpload,
  Info,
  Loader2,
  RefreshCw,
  RotateCcw,
  Save,
  Search,
  Trash2,
  X,
} from "lucide-react";
import { toast } from "sonner";

import { DemoAction } from "@/components/demo-action";
import { TimesEditor } from "@/components/schedule-times-editor";
import { RuntimeLogCard } from "@/components/settings/runtime-log-card";
import { PluginSection } from "@/components/settings/plugin-section";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { CardContent } from "@/components/ui/card";
import { SettingsFieldRow, SettingsGroup, SettingsRow } from "@/components/settings-primitives";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Skeleton } from "@/components/ui/skeleton";
import { SlowLoadHint } from "@/components/slow-load-hint";
import { Switch } from "@/components/ui/switch";
import * as api from "@/lib/api";
import { copyText } from "@/lib/clipboard";
import {
  loadScheduleConfig,
  saveSchedulePatch,
  SCHEDULE_CONFIG_KEY,
} from "@/lib/schedule-config";
import { isAutoDetected, traeProductLabel } from "@/lib/trae-client";
import { useDocumentVisible } from "@/lib/use-document-visible";
import { useTraeVariant } from "@/lib/use-trae-variant";
import {
  findRegionStatus,
  loadTraeVariantStatuses,
  TRAE_VARIANT_FALLBACK,
  TRAE_VARIANTS_KEY,
} from "@/lib/trae-variant-status";
import type { ScheduleConfig } from "@/lib/types";
import {
  traeRegionLabelOf,
  traeRegionOf,
  type TraeCapabilities,
  type TraeDeviceResetReport,
  type TraeEnvStatus,
  type TraeLogKind,
  type TraeLogsResponse,
  type TraeProfileInfo,
  type TraeProfilesOverview,
  type TraeProgramStatus,
  type TraeRegionId,
  type TraeSettings,
  type TraeVariantId,
  type TraeVariantStatus,
} from "@/lib/trae-types";
import { cn } from "@/lib/utils";
import { useCachedResource } from "@/lib/use-cached-resource";
import { useRefreshAction } from "@/lib/use-refresh-action";
import { useSlowLoading } from "@/lib/use-slow-loading";
import { useT } from "@/lib/i18n";
import type { TranslationKey } from "@/locales/zh";

// ---------------------------------------------------------------------------
// 板块骨架：与 WorkBuddy 的 SettingsPage 共用同一实现
// （`SettingsGroup` / `SettingsRow` / `SettingsFieldRow` 从共享模块导入）
// ---------------------------------------------------------------------------

/** 能力徽章。 */
function CapabilityBadge({ labelKey, supported }: { labelKey: TranslationKey; supported: boolean }) {
  const t = useT();
  return (
    <Badge variant={supported ? "secondary" : "outline"} className={cn(!supported && "text-muted-foreground")}>
      {t(labelKey)}
      {supported ? "" : t("trae.page.settings.capabilityUnsupported")}
    </Badge>
  );
}

// 程序位选中态（设置页各程序级区块共用）
//
/**
 * 本区域的**程序位**选中态：自动选中「写侧数据目录存在」的程序位（与后端快照
 * 读写同一取值点），允许显式覆盖；区域切换后旧选择自动失效。状态复用
 * `TRAE_VARIANTS_KEY` 缓存，不多发探测请求。
 *
 * 为什么需要它：设置页的快照/重置设备/运行日志都是**程序级**数据，此前把
 * `useTraeVariant` 的区域值（`cn`/`global`）直接当变体传后端 —— 服务端把区域
 * 折叠到主程序 TraeWork，只装 TraeCode CN 的机器上快照恒空、备份/重置打错客户端。
 */
function useTraeProgramVariant(region: TraeRegionId): {
  programs: TraeProgramStatus[];
  programVariant: TraeVariantId;
  programLabel: string;
  select: (variant: TraeVariantId) => void;
} {
  const { data: statuses } = useCachedResource<TraeVariantStatus[]>(
    TRAE_VARIANTS_KEY,
    loadTraeVariantStatuses,
  );
  const [override, setOverride] = useState<TraeVariantId | null>(null);
  const programs = findRegionStatus(statuses ?? TRAE_VARIANT_FALLBACK, region)?.programs ?? [];
  const auto = programs.find((program) => program.writeDataDirExists) ?? programs[0] ?? null;
  const programVariant: TraeVariantId =
    override !== null && programs.some((program) => program.variant === override)
      ? override
      : (auto?.variant ?? region);
  return {
    programs,
    programVariant,
    programLabel: programs.find((program) => program.variant === programVariant)?.label ?? "",
    select: setOverride,
  };
}

// ---------------------------------------------------------------------------
// 运行日志（原「系统日志」页的运行日志 Tab）
// ---------------------------------------------------------------------------

const KIND_OPTIONS: { value: string; labelKey: TranslationKey }[] = [
  { value: "all", labelKey: "trae.page.settings.kindAll" },
  { value: "app", labelKey: "trae.page.settings.kindApp" },
  { value: "checkin", labelKey: "trae.page.settings.kindCheckin" },
  { value: "switch", labelKey: "trae.page.settings.kindSwitch" },
];

const KIND_TONE: Record<TraeLogKind, "default" | "success" | "warning"> = {
  app: "default",
  checkin: "success",
  switch: "warning",
};

const KIND_LABEL: Record<TraeLogKind, TranslationKey> = {
  app: "trae.page.settings.kindApp",
  checkin: "trae.page.settings.kindCheckin",
  switch: "trae.page.settings.kindSwitch",
};

/**
 * 运行日志分组。
 *
 * 原先是一个独立的「系统日志」导航项；既然侧栏收敛到与 WorkBuddy 同构的五项，
 * 日志作为「排障用的设置类信息」下沉到设置页，能力本身完整保留
 * （类型/日期/关键字筛选、自动刷新、复制、导出 CSV）。
 */
function RuntimeLogsSection({ variant }: { variant: TraeVariantId }) {
  const t = useT();
  // 运行日志按产品线分家（`checkin` / `switch` 两条来源各读各的，`app` 刻意共用）。
  // 变体由页面传入（程序位值）——不能用 `useTraeVariant` 的区域值：后端会折叠到
  // 主程序 TraeWork，只装 TraeCode CN 的机器永远读到空日志。
  const [kind, setKind] = useState<string>("all");
  const [date, setDate] = useState<string>("all");
  const [keywordDraft, setKeywordDraft] = useState("");
  const [keyword, setKeyword] = useState("");
  const [autoRefresh, setAutoRefresh] = useState(true);

  /**
   * 键里带上四个筛选条件（含变体）：任何一个变了都是**另一份**结果，
   * 漏在键外就会出现「换了日期、列表还是旧的」。
   */
  const load = useCallback(
    () =>
      api.getTraeLogs({
        kind,
        date: date === "all" ? undefined : date,
        keyword: keyword || undefined,
        variant,
      }),
    [kind, date, keyword, variant],
  );

  const {
    data,
    loading,
    error,
    refresh,
  } = useCachedResource<TraeLogsResponse>(
    `trae:logs:${variant}:${kind}:${date}:${keyword}`,
    load,
  );

  /* 刷新按钮的进行中态走本 hook 而不是上面的 `loading`：该资源有 2 秒轮询、且
     「有旧值时的后台刷新」`loading` 恒为 false —— 用它驱动按钮是伪反馈（永远不转）。 */
  const { busy, run } = useRefreshAction();

  // 自动刷新只在「没有未提交的输入」时跑：否则用户正在输入关键字，
  // 每次刷新都会把列表换成旧条件的结果，看起来像在抖。
  //
  // 再加一道**可见性门控**：应用切到后台 / 窗口最小化时，2 秒一轮的轮询照跑没有意义
  // （用户看不见），只是白打接口。**2 秒这个间隔本身是产品决定，不改**——
  // 只决定「现在该不该跑」，见 `useDocumentVisible` 的文档。
  const dirty = keywordDraft !== keyword;
  const documentVisible = useDocumentVisible();
  useEffect(() => {
    if (!autoRefresh || dirty || !documentVisible) return;
    const timer = setInterval(() => void refresh(), 2000);
    return () => clearInterval(timer);
  }, [autoRefresh, dirty, documentVisible, refresh]);

  const entries = data?.entries ?? [];
  const counts = data?.counts;

  /** 未知 kind（后端新增的类型）仍回落到原始值，与改造前的表现一致。 */
  const kindText = (kind: TraeLogKind): string => {
    const key: TranslationKey | undefined = KIND_LABEL[kind];
    return key ? t(key) : kind;
  };

  const copyAll = async () => {
    if (entries.length === 0) return;
    await copyText(entries.map((entry) => `[${entry.time}] [${entry.kind}] ${entry.message}`).join("\n"));
  };

  const exportCsv = () => {
    if (entries.length === 0) return;
    const header = `${t("trae.page.settings.csvHeader")}\n`;
    const body = entries
      .map((entry) => `${entry.time}\t${kindText(entry.kind)}\t${entry.message}`)
      .join("\n");
    // BOM 前缀：Excel 不带它会按本地代码页解读，中文全乱。
    const blob = new Blob([`\ufeff${header}${body}`], { type: "text/csv;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const anchor = document.createElement("a");
    anchor.href = url;
    anchor.download = `trae-logs-${new Date().toISOString().slice(0, 10)}.csv`;
    anchor.click();
    URL.revokeObjectURL(url);
  };

  return (
    <SettingsGroup id="trae-settings-logs" title={t("trae.page.settings.logsGroup")}>
      <CardContent className="space-y-0 p-0">
      <div className="p-4 sm:p-5">
        <div className="flex flex-wrap items-center gap-2">
          <Select value={kind} onValueChange={setKind}>
            <SelectTrigger size="sm" className="w-28">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {KIND_OPTIONS.map((option) => (
                <SelectItem key={option.value} value={option.value}>
                  {t(option.labelKey)}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>

          <Select value={date} onValueChange={setDate}>
            <SelectTrigger size="sm" className="w-40">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="all">{t("trae.page.settings.allDates")}</SelectItem>
              {(data?.dates ?? []).map((day) => (
                <SelectItem key={day} value={day}>
                  {day}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>

          <div className="relative min-w-[180px] flex-1">
            <Search className="absolute left-2.5 top-1/2 size-3.5 -translate-y-1/2 text-muted-foreground" />
            <Input
              value={keywordDraft}
              onChange={(event) => setKeywordDraft(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Enter") setKeyword(keywordDraft.trim());
              }}
              placeholder={t("trae.page.settings.searchPlaceholder")}
              className="h-8 pl-8"
            />
          </div>

          <Button variant="outline" size="sm" onClick={() => setKeyword(keywordDraft.trim())}>
            <Search />
            {t("trae.page.settings.search")}
          </Button>
          <Button
            variant="ghost"
            size="sm"
            onClick={() => {
              setKeywordDraft("");
              setKeyword("");
              setKind("all");
              setDate("all");
            }}
          >
            <X />
            {t("trae.page.settings.logsReset")}
          </Button>
        </div>

        <div className="mt-3 flex flex-wrap items-center justify-between gap-3 border-t border-border/60 pt-3">
          <div className="flex flex-wrap items-center gap-3 text-xs text-muted-foreground">
            <span className="flex items-center gap-1.5">
              <Switch
                checked={autoRefresh}
                onCheckedChange={setAutoRefresh}
                aria-label={t("trae.page.settings.autoRefreshAria")}
              />
              {t("trae.page.settings.autoRefresh")}
            </span>
            {counts && (
              <span className="flex flex-wrap items-center gap-1.5">
                <span>{t("trae.page.settings.totalCount", { count: counts.all })}</span>
                <Badge variant="secondary">
                  {t("trae.page.settings.kindCount", {
                    label: t("trae.page.settings.kindApp"),
                    count: counts.app,
                  })}
                </Badge>
                <Badge variant="success">
                  {t("trae.page.settings.kindCount", {
                    label: t("trae.page.settings.kindCheckin"),
                    count: counts.checkin,
                  })}
                </Badge>
                <Badge variant="warning">
                  {t("trae.page.settings.kindCount", {
                    label: t("trae.page.settings.kindSwitch"),
                    count: counts.switch,
                  })}
                </Badge>
              </span>
            )}
          </div>
          <div className="flex items-center gap-2">
            <Button variant="ghost" size="sm" disabled={entries.length === 0} onClick={() => void copyAll()}>
              <Copy />
              {t("trae.page.settings.copy")}
            </Button>
            <Button variant="ghost" size="sm" disabled={entries.length === 0} onClick={exportCsv}>
              <Download />
              {t("trae.page.settings.exportCsv")}
            </Button>
            <Button variant="outline" size="sm" disabled={busy} onClick={() => void run(() => refresh())}>
              {busy ? <Loader2 className="animate-spin" /> : <RefreshCw />}
              {t("trae.page.settings.refresh")}
            </Button>
          </div>
        </div>
      </div>

      {error && (
        <div className="px-4 pb-4">
          <Alert variant="destructive">
            <AlertTriangle />
            <AlertTitle>{t("trae.page.settings.logsLoadFailed")}</AlertTitle>
            <AlertDescription>{error}</AlertDescription>
          </Alert>
        </div>
      )}

      <div className="border-t border-border/60">
        <div className="flex items-center justify-between border-b border-border/60 px-4 py-2.5">
          <span className="flex items-center gap-2 text-[13px] font-medium">
            <FileText className="size-4 text-muted-foreground" />
            {t("trae.page.settings.detailLabel")}
          </span>
          <span className="text-xs text-muted-foreground">
            {data ? (
              t("trae.page.settings.showing", { shown: entries.length, total: data.total })
            ) : (
              /* P3：原来这里显示文字「加载中…」—— §3.6 禁止文字型加载态，
                 改用 `Skeleton` 占位（尺寸贴近真实文案，避免加载完跳动）。 */
              <Skeleton className="inline-block h-3 w-20 align-middle" />
            )}
          </span>
        </div>

        <div className="max-h-[420px] overflow-auto">
          {loading && !data ? (
            <div className="space-y-2 p-4">
              {Array.from({ length: 6 }, (_, index) => (
                <Skeleton key={index} className="h-5 w-full" />
              ))}
            </div>
          ) : entries.length === 0 ? (
            <div className="flex flex-col items-center gap-2 px-4 py-12 text-center">
              <Trash2 className="size-7 text-muted-foreground/50" />
              <p className="text-sm font-medium">{t("trae.page.settings.logsEmptyTitle")}</p>
              <p className="max-w-md text-xs text-muted-foreground">
                {t("trae.page.settings.logsEmptyBody")}
              </p>
            </div>
          ) : (
            <ul className="divide-y divide-border/60">
              {entries.map((entry, index) => (
                <li
                  key={`${entry.time}-${index}`}
                  className="flex items-start gap-3 px-4 py-2 font-mono text-xs hover:bg-muted/40"
                >
                  <span className="shrink-0 text-muted-foreground">
                    {entry.time || t("trae.page.settings.noTime")}
                  </span>
                  <Badge variant={KIND_TONE[entry.kind] ?? "secondary"} className="shrink-0 font-sans">
                    {kindText(entry.kind)}
                  </Badge>
                  <span className="break-all leading-5">{entry.message}</span>
                </li>
              ))}
            </ul>
          )}
        </div>
      </div>

      {/* 边界说明与文件状态：不写清楚，用户会把「日志是空的」当成 bug。 */}
      <div className="border-t border-border/60 px-4 py-3">
        <p className="text-xs leading-5 text-muted-foreground">
          {data?.note ?? t("trae.page.settings.noteFallback")}
        </p>
        <ul className="mt-2 space-y-1">
          {(data?.sources ?? []).map((source) => (
            <li key={source.kind} className="flex flex-wrap items-center gap-2">
              <Badge variant={source.exists ? "success" : "outline"}>
                {source.exists ? t("trae.page.settings.sourceExists") : t("trae.page.settings.sourceMissing")}
              </Badge>
              <span className="break-all font-mono text-[11px] text-muted-foreground">{source.path}</span>
            </li>
          ))}
        </ul>
        {data?.logDir && (
          <p className="mt-2 break-all font-mono text-[11px] text-muted-foreground">
            {t("trae.page.settings.logDir", { dir: data.logDir })}
          </p>
        )}
      </div>
      </CardContent>
    </SettingsGroup>
  );
}

// ---------------------------------------------------------------------------
// 登录态快照（原「登录态快照」页）
// ---------------------------------------------------------------------------

/**
 * 登录态快照分组。
 *
 * 快照保存的是 Trae 客户端 userData 下 9 类核心文件，用于把账号的完整登录态
 * 在「当前」与「目标」之间搬运。原先是一个独立导航项，现下沉到设置页。
 *
 * **恢复是高级操作**：它会直接覆盖客户端当前登录态，因此这里保留行内风险标注
 * 与二次确认 Dialog；常规路径应使用「账号管理」页的「切换」（切换会先自动保存快照）。
 */
function ProfilesSection({
  data,
  loading,
  busy,
  programVariant,
  programs,
  onProgramChange,
  onReload,
  onRun,
}: {
  data: TraeProfilesOverview | null;
  loading: boolean;
  busy: string | null;
  /** 生效的**程序位**变体：快照/备份/恢复/删除都打在这个客户端上（勿传区域值，后端会折叠到主程序 TraeWork）。 */
  programVariant: TraeVariantId;
  /** 本区域程序位清单（选择器数据源）。 */
  programs: TraeProgramStatus[];
  /** 用户切换程序位。 */
  onProgramChange: (variant: TraeVariantId) => void;
  onReload: () => void | Promise<void>;
  onRun: (key: string, label: string, action: () => Promise<unknown>) => Promise<void>;
}) {
  const t = useT();
  /* 「刷新」按钮的点击反馈。名字避开 prop `busy`（那是备份/恢复/删除的按键 busy）。
     `loading` 之外的 `pending` 由父组件叠进 `loading` prop（见挂载处注释），
     因此这里的判据同时覆盖「有旧值时的后台刷新」。 */
  const { busy: reloadBusy, run: runReload } = useRefreshAction();
  /* ★ 慢加载提示（issue #188）：程序位清单是本页唯一会「整块空白」的区块。 */
  const slowLoading = useSlowLoading(loading);
  const [backupSlot, setBackupSlot] = useState("");
  const [pendingDelete, setPendingDelete] = useState<TraeProfileInfo | null>(null);
  const [pendingRestore, setPendingRestore] = useState<TraeProfileInfo | null>(null);

  const profiles = data?.profiles ?? [];

  return (
    <SettingsGroup id="trae-settings-profiles" title={t("trae.page.settings.profilesGroup")}>
      <CardContent className="space-y-0 p-0">
      <SettingsRow className="flex-wrap gap-y-1">
        <div className="flex flex-wrap items-center gap-x-6 gap-y-2 text-[12.5px]">
          <span className="text-muted-foreground">
            {t("trae.page.settings.currentAccount")}
            {/* 主文本给**展示名**（账号库里的 `name`），uid 退到次要位置：
                本页的槽位行（`profile.slot`）本身就是 uid，用户要对照的是它，
                所以 uid 不能丢，但也不该占据「谁」这个位置。 */}
            <span className="ml-2 font-medium text-foreground">
              {data?.currentAccountName ?? data?.currentAccount ?? t("trae.page.settings.unknown")}
            </span>
            {data?.currentAccountName && data?.currentAccount && (
              <span className="ml-1.5 text-xs text-muted-foreground/70">{data.currentAccount}</span>
            )}
          </span>
          <span className="flex items-center gap-2">
            {t("trae.page.settings.clientLabel")}
            <span
              className={cn(
                "inline-flex items-center gap-1.5 font-medium",
                data?.clientRunning ? "text-success" : "text-muted-foreground",
              )}
            >
              <span
                className={cn(
                  "size-2 rounded-full",
                  data?.clientRunning ? "bg-success" : "bg-muted-foreground/50",
                )}
              />
              {data?.clientRunning ? t("trae.page.settings.running") : t("trae.page.settings.notRunning")}
            </span>
          </span>
          <span className="text-muted-foreground">
            {t("trae.page.settings.snapshotCount", { count: profiles.length })}
          </span>
        </div>
        <div className="flex items-center gap-2">
          <span className="text-[12.5px] text-muted-foreground">
            {t("trae.page.settings.programLabel")}
          </span>
          {/* 程序位选择器：本区块的数据目录/快照列表/备份恢复删除全部跟着它走。 */}
          <Select
            value={programVariant}
            onValueChange={(next) => onProgramChange(next as TraeVariantId)}
          >
            <SelectTrigger
              size="sm"
              className="w-40"
              aria-label={t("trae.page.settings.programLabel")}
            >
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {programs.map((program) => (
                <SelectItem key={program.variant} value={program.variant}>
                  {program.label}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
          <Button
            variant="ghost"
            size="sm"
            disabled={reloadBusy || loading}
            onClick={() => void runReload(() => onReload())}
          >
            {reloadBusy || loading ? <Loader2 className="animate-spin" /> : <RefreshCw />}
            {t("trae.page.settings.refresh")}
          </Button>
        </div>
      </SettingsRow>

      {data?.dataDir && (
        <div className="border-b border-border/50 px-4 py-2.5 text-xs text-muted-foreground">
          {t("trae.page.settings.dataDirLabel")}
          <code className="font-mono">{data.dataDir}</code>
        </div>
      )}

      <SettingsFieldRow
        label={t("trae.page.settings.backupLabel")}
        description={t("trae.page.settings.backupDesc", { count: data?.coreEntryCount ?? 9 })}
        htmlFor="trae-backup-slot"
      >
        <div className="flex w-full flex-wrap items-center justify-end gap-2 sm:w-auto">
          <Input
            id="trae-backup-slot"
            className="h-8 sm:w-56"
            value={backupSlot}
            onChange={(event) => setBackupSlot(event.target.value)}
            placeholder={t("trae.page.settings.slotPlaceholder")}
          />
          <DemoAction>
            <Button
              size="sm"
              variant="outline"
              disabled={!backupSlot.trim() || busy === "backup"}
              onClick={() =>
                void onRun("backup", t("trae.page.settings.backup"), () =>
                  api.traeBackupProfile(backupSlot.trim(), programVariant),
                ).then(() => setBackupSlot(""))
              }
            >
              {busy === "backup" ? <Loader2 className="animate-spin" /> : <HardDriveUpload />}
              {t("trae.page.settings.backup")}
            </Button>
          </DemoAction>
        </div>
      </SettingsFieldRow>

      {loading && !data ? (
        <div className="space-y-2 p-4 sm:p-5">
          {slowLoading ? (
            <SlowLoadHint onRetry={() => void runReload(onReload)} retrying={reloadBusy} />
          ) : null}
          <Skeleton className="h-14 w-full" />
          <Skeleton className="h-14 w-full" />
        </div>
      ) : profiles.length === 0 ? (
        <p className="px-4 py-8 text-center text-sm text-muted-foreground">
          {t("trae.page.settings.profilesEmpty")}
        </p>
      ) : (
        <div className="divide-y divide-border/50">
          {profiles.map((profile) => (
            <div key={profile.slot} className="flex flex-wrap items-center justify-between gap-3 px-4 py-3">
              <div className="min-w-0">
                <div className="flex flex-wrap items-center gap-2">
                  <span className="truncate text-[13px] font-medium">{profile.slot}</span>
                  {profile.slot === "last" && (
                    <Badge variant="outline">{t("trae.page.settings.fallbackSlot")}</Badge>
                  )}
                  {profile.slot === data?.currentAccount && (
                    <Badge variant="secondary">{t("trae.page.settings.currentAccount")}</Badge>
                  )}
                </div>
                <div className="mt-1 flex flex-wrap items-center gap-x-5 gap-y-1 text-xs text-muted-foreground">
                  <span>{profile.sizeText}</span>
                  <span>{t("trae.page.settings.fileCount", { count: profile.fileCount })}</span>
                  <span>{t("trae.page.settings.updatedAt", { time: profile.lastModified })}</span>
                </div>
              </div>
              <div className="flex shrink-0 items-center gap-1.5">
                <DemoAction>
                  <Button
                    variant="outline"
                    size="sm"
                    disabled={busy === `restore-${profile.slot}`}
                    onClick={() => setPendingRestore(profile)}
                  >
                    {busy === `restore-${profile.slot}` ? (
                      <Loader2 className="animate-spin" />
                    ) : (
                      <HardDriveDownload />
                    )}
                    {t("trae.page.settings.restore")}
                  </Button>
                </DemoAction>
                <DemoAction>
                  <Button
                    variant="ghost"
                    size="sm"
                    className="text-destructive hover:text-destructive"
                    disabled={busy === `delete-${profile.slot}`}
                    onClick={() => setPendingDelete(profile)}
                  >
                    <Trash2 />
                    {t("trae.page.settings.delete")}
                  </Button>
                </DemoAction>
              </div>
            </div>
          ))}
        </div>
      )}

      <div className="border-t border-border/60 px-4 py-3 text-xs leading-5 text-muted-foreground">
        {t("trae.page.settings.profilesFooter")}
      </div>

      {/* 恢复确认：明确告知会覆盖当前登录态 */}
      <Dialog open={pendingRestore !== null} onOpenChange={(open) => !open && setPendingRestore(null)}>
        <DialogContent className="sm:max-w-md">
          <DialogHeader>
            <DialogTitle>{t("trae.page.settings.restoreTitle")}</DialogTitle>
            <DialogDescription>
              {t("trae.page.settings.restoreBodyLead", { slot: pendingRestore?.slot ?? "" })}
              <strong className="font-medium text-foreground">
                {t("trae.page.settings.restoreBodyStrong")}
              </strong>
              {t("trae.page.settings.restoreBodyTail")}
            </DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button variant="outline" onClick={() => setPendingRestore(null)}>
              {t("trae.page.settings.cancel")}
            </Button>
            <Button
              onClick={() => {
                const target = pendingRestore;
                if (!target) return;
                setPendingRestore(null);
                void onRun(`restore-${target.slot}`, t("trae.page.settings.restore"), () =>
                  api.traeRestoreProfile(target.slot, programVariant),
                );
              }}
            >
              {t("trae.page.settings.restoreConfirm")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      {/* 删除确认 */}
      <Dialog open={pendingDelete !== null} onOpenChange={(open) => !open && setPendingDelete(null)}>
        <DialogContent className="sm:max-w-md">
          <DialogHeader>
            <DialogTitle>{t("trae.page.settings.deleteTitle")}</DialogTitle>
            <DialogDescription>
              {t("trae.page.settings.deleteBody", {
                slot: pendingDelete?.slot ?? "",
                count: pendingDelete?.fileCount ?? 0,
                size: pendingDelete?.sizeText ?? "",
              })}
            </DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button variant="outline" onClick={() => setPendingDelete(null)}>
              {t("trae.page.settings.cancel")}
            </Button>
            <Button
              variant="destructive"
              onClick={() => {
                const target = pendingDelete;
                if (!target) return;
                setPendingDelete(null);
                void onRun(`delete-${target.slot}`, t("trae.page.settings.delete"), () =>
                  api.traeDeleteProfile(target.slot, programVariant),
                );
              }}
            >
              {t("trae.page.settings.delete")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
      </CardContent>
    </SettingsGroup>
  );
}

// ---------------------------------------------------------------------------
// 页面
// ---------------------------------------------------------------------------

/**
 * 设置页除「设置项」之外的只读快照。
 *
 * 设置项本身不在这里：它与账号页的「跳过今日已签到」开关是同一份
 * `get_trae_settings`，因此单独一把键 `trae:settings`、两个页面共用。
 */
interface SettingsPageSnapshot {
  env: TraeEnvStatus;
  capabilities: TraeCapabilities;
  profiles: TraeProfilesOverview;
}

// ---------------------------------------------------------------------------
// 平台插件分区
// ---------------------------------------------------------------------------

/** 共享：设置项读写（与账号页共用 `trae:settings`，乐观更新）。 */
function useTraeSettingsState() {
  const t = useT();
  const [saving, setSaving] = useState(false);
  const { data: settings, patch: patchSettings } = useCachedResource<TraeSettings>(
    "trae:settings",
    api.getTraeSettings,
  );

  async function patch(next: Partial<TraeSettings>) {
    if (!settings) return;
    const previous = settings;
    setSaving(true);
    patchSettings((prev) => ({ ...prev, ...next }));
    try {
      const saved = await api.saveTraeSettings(next);
      patchSettings(() => saved);
    } catch (e) {
      patchSettings(() => previous);
      toast.error(t("trae.page.settings.saveFailed"), { description: api.asError(e) });
    } finally {
      setSaving(false);
    }
  }

  return { t, settings, patchSettings, patch, saving };
}

/** 共享：程序位 + 只读快照（env / capabilities / profiles）。 */
function useTraePageSnapshot() {
  const [variant] = useTraeVariant();
  const program = useTraeProgramVariant(variant);
  const loadSnapshot = useCallback(async (): Promise<SettingsPageSnapshot> => {
    const [envData, capabilityData, profileData] = await Promise.all([
      api.getTraeEnv(),
      api.getTraeCapabilities(),
      api.getTraeProfiles(program.programVariant),
    ]);
    return { env: envData, capabilities: capabilityData, profiles: profileData };
  }, [program.programVariant]);
  const snapshot = useCachedResource<SettingsPageSnapshot>(
    `trae:settings-page:${program.programVariant}`,
    loadSnapshot,
  );
  return { variant, program, ...snapshot };
}

/** 共享：Trae 排程读写（自动签到 / JWT 自动续期同属 `schedule_config.json`）。 */
function useTraeScheduleState() {
  const t = useT();
  const [scheduleSaving, setScheduleSaving] = useState(false);
  const { data: schedule, patch: patchSchedule } = useCachedResource<ScheduleConfig>(
    SCHEDULE_CONFIG_KEY,
    loadScheduleConfig,
  );

  async function saveSchedule(next: Partial<ScheduleConfig>, failureKey: TranslationKey) {
    if (!schedule || scheduleSaving) return;
    const previous = schedule;
    setScheduleSaving(true);
    patchSchedule((prev) => ({ ...prev, ...next }));
    try {
      const saved = await saveSchedulePatch(previous, next);
      patchSchedule(() => saved);
    } catch (e) {
      patchSchedule(() => previous);
      toast.error(t(failureKey), { description: api.asError(e) });
    } finally {
      setScheduleSaving(false);
    }
  }

  return { t, schedule, scheduleSaving, saveSchedule };
}

/** 配置与接入 › 账号与登录：登录态快照（Profiles）与官方站点入口。 */
export function TraeProfilesSection() {
  const t = useT();
  const { variant, program, data: pageSnapshot, loading, pending, refresh: load } =
    useTraePageSnapshot();
  const [busy, setBusy] = useState<string | null>(null);

  const { data: variantStatuses } = useCachedResource<TraeVariantStatus[]>(
    TRAE_VARIANTS_KEY,
    loadTraeVariantStatuses,
  );
  const consoleBase =
    findRegionStatus(variantStatuses ?? TRAE_VARIANT_FALLBACK, variant)?.consoleBase ?? null;

  async function runProfileAction(key: string, label: string, action: () => Promise<unknown>) {
    setBusy(key);
    try {
      await action();
      toast.success(t("trae.page.settings.actionDone", { label }));
      await load();
    } catch (e) {
      toast.error(t("trae.page.settings.actionFailed", { label }), { description: api.asError(e) });
    } finally {
      setBusy(null);
    }
  }

  return (
    <>
      <ProfilesSection
        data={pageSnapshot?.profiles ?? null}
        loading={loading || pending}
        busy={busy}
        programVariant={program.programVariant}
        programs={program.programs}
        onProgramChange={program.select}
        onReload={() => load()}
        onRun={runProfileAction}
      />
      <SettingsGroup id="trae-settings-about" title={t("trae.page.settings.aboutGroup")}>
        <CardContent className="space-y-0 p-0">
          <SettingsRow className="flex-wrap gap-y-2">
            <div className="min-w-0">
              <div className="text-[12.5px] font-[550] leading-4">
                {t("trae.page.settings.aboutTitle")}
              </div>
              <p className="mt-0.5 text-[11.5px] leading-4 text-muted-foreground">
                {t("trae.page.settings.aboutDesc")}
              </p>
            </div>
            {consoleBase ? (
              <Button variant="ghost" size="sm" asChild>
                <a href={consoleBase} target="_blank" rel="noreferrer">
                  <ExternalLink />
                  {consoleBase.replace(/^https?:\/\//, "")}
                </a>
              </Button>
            ) : (
              <span className="text-[11.5px] text-muted-foreground">
                {t("trae.page.settings.aboutUnknownSite")}
              </span>
            )}
          </SettingsRow>
        </CardContent>
      </SettingsGroup>
    </>
  );
}

/** 配置与接入 › 客户端：客户端检测 + 当前区域客户端路径。 */
export function TraeClientSection() {
  const { t, settings, patchSettings, patch, saving } = useTraeSettingsState();
  const { variant, data: pageSnapshot, loading } = useTraePageSnapshot();
  const env = pageSnapshot?.env ?? null;
  const capabilities = pageSnapshot?.capabilities ?? null;
  const productLabel = traeProductLabel(env);
  const autoDetected = isAutoDetected(env);
  const region = traeRegionOf(variant);
  const regionPath = settings?.traePaths?.[region] ?? "";
  const configuredPath = (env?.configuredPaths?.[region] ?? "").trim();
  const pathStale = configuredPath.length > 0 && env?.configuredPathsExist?.[region] === false;

  function saveRegionPath(next: string) {
    if (!settings) return;
    const trimmed = next.trim();
    const nextPaths = { ...settings.traePaths };
    if (trimmed) nextPaths[region] = trimmed;
    else delete nextPaths[region];
    void patch({ traePaths: nextPaths });
  }

  if (loading && !settings) {
    return <Skeleton className="h-40 w-full" />;
  }

  return (
    <SettingsGroup id="trae-settings-client" title={t("trae.page.settings.clientGroup")}>
      <CardContent className="space-y-0 p-0">
        <SettingsRow className="flex-wrap gap-y-2">
          <div className="flex flex-wrap items-center gap-x-6 gap-y-2 text-[12.5px]">
            <span className="flex items-center gap-2">
              {t("trae.page.settings.installLabel")}
              <span
                className={cn("font-medium", env?.installed ? "text-success" : "text-muted-foreground")}
              >
                {env?.installed
                  ? env.version
                    ? t("trae.page.settings.detectedVersion", { version: env.version })
                    : t("trae.page.settings.detected")
                  : t("trae.page.settings.notDetected")}
              </span>
              {env?.installed && productLabel && <Badge variant="secondary">{productLabel}</Badge>}
            </span>
            <span className="flex items-center gap-2">
              {t("trae.page.settings.runLabel")}
              <span className={cn("font-medium", env?.running ? "text-success" : "text-muted-foreground")}>
                {env?.running ? t("trae.page.settings.running") : t("trae.page.settings.notRunning")}
              </span>
            </span>
            <Badge variant="outline">
              {t("trae.page.settings.platform", {
                name: capabilities?.platform ?? env?.platform ?? t("trae.page.settings.unknown"),
              })}
            </Badge>
          </div>
        </SettingsRow>

        {autoDetected && (env?.path || env?.dataDir) && (
          <div className="border-b border-border/50 px-4 py-3">
            <div className="space-y-1.5 rounded-md border bg-muted/40 px-3 py-2.5">
              <div className="flex flex-wrap items-baseline gap-x-2 gap-y-1 text-xs">
                <span className="shrink-0 text-muted-foreground">
                  {t("trae.page.settings.autoDetectPath")}
                </span>
                <code className="break-all font-mono text-foreground">{env?.path ?? "—"}</code>
              </div>
              <div className="flex flex-wrap items-baseline gap-x-2 gap-y-1 text-xs">
                <span className="shrink-0 text-muted-foreground">
                  {t("trae.page.settings.autoDetectDataDir")}
                </span>
                <code className="break-all font-mono text-foreground">{env?.dataDir ?? "—"}</code>
                {env?.dataDir && !env.dataDirExists && (
                  <Badge variant="destructive">{t("trae.page.settings.dirMissing")}</Badge>
                )}
              </div>
              <p className="text-xs leading-5 text-muted-foreground">
                {t("trae.page.settings.multiLead")}
                <code className="font-mono">TRAE SOLO CN</code>
                {t("trae.page.settings.multiSep")}
                <code className="font-mono">Trae CN</code>
                {t("trae.page.settings.multiTail")}
              </p>
            </div>
          </div>
        )}

        <SettingsFieldRow
          label={t("trae.page.settings.pathLabel")}
          description={t("trae.page.settings.pathDesc", { region: traeRegionLabelOf(variant) })}
          htmlFor="trae-path"
        >
          <div className="flex w-full flex-wrap items-center justify-end gap-2 sm:w-auto">
            <Input
              id="trae-path"
              className="h-8 sm:w-80"
              value={regionPath}
              onChange={(event) =>
                patchSettings((prev) => ({
                  ...prev,
                  traePaths: { ...prev.traePaths, [region]: event.target.value },
                }))
              }
              placeholder={env?.path ?? t("trae.page.settings.pathPlaceholder")}
            />
            <Button size="sm" variant="outline" disabled={saving} onClick={() => saveRegionPath(regionPath)}>
              {saving ? <Loader2 className="animate-spin" /> : <Save />}
              {t("trae.page.settings.save")}
            </Button>
          </div>
        </SettingsFieldRow>
        {pathStale && (
          <div
            role="status"
            className="flex items-start gap-2 border-t border-border px-4 py-3 text-xs leading-5 text-warning"
          >
            <AlertTriangle className="mt-0.5 size-3.5 shrink-0" aria-hidden />
            <span className="min-w-0 break-words">
              {t("trae.page.settings.pathStale", {
                region: traeRegionLabelOf(variant),
                path: env?.path ?? "—",
              })}
            </span>
          </div>
        )}
      </CardContent>
    </SettingsGroup>
  );
}

/** 配置与接入 › 端口与网络：代理端口 / API 端口 / 代理域名。 */
export function TraeNetworkSection() {
  const { t, settings, patchSettings, patch } = useTraeSettingsState();

  return (
    <SettingsGroup id="trae-settings-network" title={t("trae.page.settings.networkGroup")}>
      <CardContent className="space-y-0 p-0">
        <SettingsFieldRow
          label={t("trae.page.settings.proxyPortLabel")}
          description={t("trae.page.settings.proxyPortDesc")}
          htmlFor="trae-proxy-port"
        >
          <Input
            id="trae-proxy-port"
            className="h-8 w-full sm:w-40"
            inputMode="numeric"
            value={settings?.proxyPort ?? ""}
            onChange={(event) =>
              patchSettings((prev) => ({ ...prev, proxyPort: Number(event.target.value) || 0 }))
            }
            onBlur={() => void patch({ proxyPort: settings?.proxyPort ?? 8899 })}
          />
        </SettingsFieldRow>
        <SettingsFieldRow
          label={t("trae.page.settings.apiPortLabel")}
          description={t("trae.page.settings.apiPortDesc")}
          htmlFor="trae-api-port"
        >
          <Input
            id="trae-api-port"
            className="h-8 w-full sm:w-40"
            inputMode="numeric"
            value={settings?.apiPort ?? ""}
            onChange={(event) =>
              patchSettings((prev) => ({ ...prev, apiPort: Number(event.target.value) || 0 }))
            }
            onBlur={() => void patch({ apiPort: settings?.apiPort ?? 57894 })}
          />
        </SettingsFieldRow>
        <SettingsFieldRow
          label={t("trae.page.settings.proxyDomainsLabel")}
          description={t("trae.page.settings.proxyDomainsDesc")}
          htmlFor="trae-domains"
        >
          <Input
            id="trae-domains"
            className="h-8 w-full font-mono text-xs sm:w-80"
            value={settings?.proxyDomains ?? ""}
            onChange={(event) => patchSettings((prev) => ({ ...prev, proxyDomains: event.target.value }))}
            onBlur={() => void patch({ proxyDomains: settings?.proxyDomains ?? "" })}
          />
        </SettingsFieldRow>
      </CardContent>
    </SettingsGroup>
  );
}

/** 自动化 › 计划任务：自动签到排程 + JWT 自动续期排程。 */
export function TraeScheduleSection() {
  const { t, schedule, scheduleSaving, saveSchedule } = useTraeScheduleState();

  return (
    <>
      <SettingsGroup id="trae-settings-auto-checkin" title={t("trae.page.settings.autoCheckinGroup")}>
        <CardContent className="space-y-0 p-0">
          <SettingsFieldRow
            label={t("trae.page.settings.autoCheckinEnable")}
            description={t("trae.page.settings.autoCheckinDesc")}
          >
            <Switch
              checked={schedule?.trae_checkin_enabled ?? false}
              disabled={!schedule || scheduleSaving}
              onCheckedChange={(checked) =>
                void saveSchedule({ trae_checkin_enabled: checked }, "trae.page.settings.autoCheckinSaveFailed")
              }
              aria-label={t("trae.page.settings.autoCheckinEnable")}
            />
          </SettingsFieldRow>
          <SettingsFieldRow
            label={t("trae.page.settings.checkinTimesLabel")}
            description={t("trae.page.settings.checkinTimesDesc")}
            htmlFor="trae-checkin-time"
          >
            <TimesEditor
              id="trae-checkin-time"
              times={schedule?.trae_checkin_times ?? []}
              jitter={schedule?.trae_checkin_jitter_minutes ?? 0}
              disabled={!schedule || scheduleSaving}
              onChange={(times) =>
                void saveSchedule({ trae_checkin_times: times }, "trae.page.settings.autoCheckinSaveFailed")
              }
              onJitterChange={(minutes) =>
                void saveSchedule(
                  { trae_checkin_jitter_minutes: minutes },
                  "trae.page.settings.autoCheckinSaveFailed",
                )
              }
            />
          </SettingsFieldRow>
        </CardContent>
      </SettingsGroup>

      <SettingsGroup id="trae-settings-jwt-refresh" title={t("trae.page.settings.jwtRefreshGroup")}>
        <CardContent className="space-y-0 p-0">
          <SettingsFieldRow
            label={t("trae.page.settings.jwtRefreshEnable")}
            description={t("trae.page.settings.jwtRefreshDesc")}
          >
            <Switch
              checked={schedule?.trae_jwt_refresh_enabled ?? false}
              disabled={!schedule || scheduleSaving}
              onCheckedChange={(checked) =>
                void saveSchedule(
                  { trae_jwt_refresh_enabled: checked },
                  "trae.page.settings.jwtRefreshSaveFailed",
                )
              }
              aria-label={t("trae.page.settings.jwtRefreshEnable")}
            />
          </SettingsFieldRow>
          <SettingsFieldRow
            label={t("trae.page.settings.jwtRefreshTimesLabel")}
            description={t("trae.page.settings.jwtRefreshTimesDesc")}
            htmlFor="trae-jwt-refresh-time"
          >
            <TimesEditor
              id="trae-jwt-refresh-time"
              times={schedule?.trae_jwt_refresh_times ?? []}
              jitter={schedule?.trae_jwt_refresh_jitter_minutes ?? 0}
              disabled={!schedule || scheduleSaving}
              onChange={(times) =>
                void saveSchedule({ trae_jwt_refresh_times: times }, "trae.page.settings.jwtRefreshSaveFailed")
              }
              onJitterChange={(minutes) =>
                void saveSchedule(
                  { trae_jwt_refresh_jitter_minutes: minutes },
                  "trae.page.settings.jwtRefreshSaveFailed",
                )
              }
            />
          </SettingsFieldRow>
        </CardContent>
      </SettingsGroup>
    </>
  );
}

/** 自动化 › 签到与积分：签到策略（跳过今日已签到 / 跳过已过期 / 重试次数）。 */
export function TraeCheckinPolicySection() {
  const { t, settings, patchSettings, patch, saving } = useTraeSettingsState();

  return (
    <SettingsGroup id="trae-settings-checkin" title={t("trae.page.settings.checkinGroup")}>
      <CardContent className="space-y-0 p-0">
        <SettingsFieldRow
          label={t("trae.page.settings.skipCheckedLabel")}
          description={t("trae.page.settings.skipCheckedDesc")}
        >
          <Switch
            checked={settings?.checkinSkipChecked ?? true}
            disabled={saving}
            onCheckedChange={(checked) => void patch({ checkinSkipChecked: checked })}
            aria-label={t("trae.page.settings.skipCheckedLabel")}
          />
        </SettingsFieldRow>
        <SettingsFieldRow
          label={t("trae.page.settings.skipExpiredLabel")}
          description={t("trae.page.settings.skipExpiredDesc")}
        >
          <Switch
            checked={settings?.checkinSkipExpired ?? true}
            disabled={saving}
            onCheckedChange={(checked) => void patch({ checkinSkipExpired: checked })}
            aria-label={t("trae.page.settings.skipExpiredLabel")}
          />
        </SettingsFieldRow>
        <SettingsFieldRow
          label={t("trae.page.settings.retryLabel")}
          description={t("trae.page.settings.retryDesc")}
          htmlFor="trae-retry"
        >
          <Input
            id="trae-retry"
            className="h-8 w-full sm:w-24"
            inputMode="numeric"
            value={settings?.retry ?? 1}
            onChange={(event) =>
              patchSettings((prev) => ({ ...prev, retry: Number(event.target.value) || 0 }))
            }
            onBlur={() => void patch({ retry: settings?.retry ?? 1 })}
          />
        </SettingsFieldRow>
      </CardContent>
    </SettingsGroup>
  );
}

/** 权限与诊断：设备标识重置 + 平台能力矩阵。 */
export function TraeDiagnosticsSection() {
  const t = useT();
  const { program, data: pageSnapshot, refresh: load } = useTraePageSnapshot();
  const capabilities = pageSnapshot?.capabilities ?? null;
  const [resetOpen, setResetOpen] = useState(false);
  const [resetBusy, setResetBusy] = useState(false);
  const [resetReport, setResetReport] = useState<TraeDeviceResetReport | null>(null);

  async function runResetDevice() {
    setResetBusy(true);
    try {
      const report = await api.traeResetDevice(program.programVariant);
      setResetReport(report);
      toast.success(t("trae.page.settings.resetDone"), {
        description: t("trae.page.settings.resetLayers", {
          done: report.resetCount,
          total: report.totalLayers,
        }),
      });
      await load();
    } catch (e) {
      toast.error(t("trae.page.settings.resetFailed"), { description: api.asError(e) });
    } finally {
      setResetBusy(false);
    }
  }

  return (
    <>
      <SettingsGroup id="trae-settings-device" title={t("trae.page.settings.deviceGroup")}>
        <CardContent className="space-y-0 p-0">
          <SettingsFieldRow
            label={t("trae.page.settings.resetLabel")}
            description={t("trae.page.settings.resetDesc")}
            operational
          >
            <Button
              variant="outline"
              size="sm"
              disabled={resetBusy || !capabilities?.clientDetection}
              onClick={() => setResetOpen(true)}
            >
              {resetBusy ? <Loader2 className="animate-spin" /> : <RotateCcw />}
              {t("trae.page.settings.reset")}
            </Button>
          </SettingsFieldRow>
          <p className="border-t px-4 py-3 text-xs leading-5 text-muted-foreground">
            {t("trae.page.settings.deviceInterlockHint")}
          </p>
          {resetReport && (
            <div className="space-y-1.5 px-4 py-3">
              <div className="text-xs text-muted-foreground">
                {t("trae.page.settings.resetResultPrefix")}
                {t("trae.page.settings.resetLayers", {
                  done: resetReport.resetCount,
                  total: resetReport.totalLayers,
                })}
              </div>
              {resetReport.steps.map((step) => (
                <div key={step.layer} className="flex items-center gap-2 text-xs">
                  <Badge variant={step.status === "ok" ? "success" : "outline"}>
                    {step.status === "ok"
                      ? t("trae.page.settings.stepOk")
                      : step.status === "unsupported"
                        ? t("trae.page.settings.stepUnsupported")
                        : t("trae.page.settings.stepSkipped")}
                  </Badge>
                  <span className="text-muted-foreground">
                    {step.label}
                    {step.reason ? ` — ${step.reason}` : ""}
                  </span>
                </div>
              ))}
            </div>
          )}
        </CardContent>
      </SettingsGroup>

      <SettingsGroup id="trae-settings-capabilities" title={t("trae.page.settings.capabilitiesGroup")}>
        <CardContent className="space-y-0 p-0">
          <div className="px-4 py-3.5">
            <div className="flex flex-wrap gap-2">
              <CapabilityBadge
                labelKey="trae.page.settings.capClientDetection"
                supported={capabilities?.clientDetection ?? false}
              />
              <CapabilityBadge
                labelKey="trae.page.settings.capProcessControl"
                supported={capabilities?.processControl ?? false}
              />
              <CapabilityBadge
                labelKey="trae.page.settings.capScheduledTask"
                supported={capabilities?.scheduledTask ?? false}
              />
              <CapabilityBadge
                labelKey="trae.page.settings.capMachineGuid"
                supported={capabilities?.machineGuidReset ?? false}
              />
            </div>
            <p className="mt-3 flex items-start gap-1.5 text-xs leading-5 text-muted-foreground">
              <Info className="mt-0.5 size-3.5 shrink-0" />
              {t("trae.page.settings.capabilitiesNote")}
            </p>
          </div>
          {capabilities && capabilities.unsupported.length > 0 && (
            <div className="space-y-1.5 border-t border-border/50 px-4 py-3">
              {capabilities.unsupported.map((item) => (
                <div key={item.capability} className="text-xs text-muted-foreground">
                  {t("trae.page.settings.capabilityRow", {
                    label: item.label,
                    on: item.supportedOn,
                    reason: item.reason,
                  })}
                </div>
              ))}
            </div>
          )}
        </CardContent>
      </SettingsGroup>

      <Dialog open={resetOpen} onOpenChange={setResetOpen}>
        <DialogContent className="sm:max-w-md">
          <DialogHeader>
            <DialogTitle>{t("trae.page.settings.resetLabel")}</DialogTitle>
            <DialogDescription>
              {t("trae.page.settings.resetDialogDesc")}
              <br />
              {t("trae.page.settings.programLabel")}: {program.programLabel || program.programVariant}
            </DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button variant="outline" onClick={() => setResetOpen(false)}>
              {t("trae.page.settings.cancel")}
            </Button>
            <Button
              onClick={() => {
                setResetOpen(false);
                void runResetDevice();
              }}
            >
              {t("trae.page.settings.resetConfirm")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </>
  );
}

/** 权限与诊断 › 日志：日志保留天数 + Trae 客户端日志 + 本工具运行日志。 */
export function TraeLogsSection() {
  const { t, settings, patchSettings, patch } = useTraeSettingsState();
  const { program } = useTraePageSnapshot();

  return (
    <>
      <SettingsGroup id="trae-settings-log-retention" title={t("trae.page.settings.logRetentionGroup")}>
        <CardContent className="space-y-0 p-0">
          <SettingsFieldRow
            label={t("trae.page.settings.logRetentionLabel")}
            description={t("trae.page.settings.logRetentionDesc")}
            htmlFor="trae-log-retention"
          >
            <Input
              id="trae-log-retention"
              className="h-8 w-full sm:w-24"
              inputMode="numeric"
              value={settings?.logRetentionDays ?? 30}
              onChange={(event) =>
                patchSettings((prev) => ({ ...prev, logRetentionDays: Number(event.target.value) || 0 }))
              }
              onBlur={() => void patch({ logRetentionDays: settings?.logRetentionDays ?? 30 })}
            />
          </SettingsFieldRow>
        </CardContent>
      </SettingsGroup>
      <RuntimeLogsSection variant={program.programVariant} />
      <RuntimeLogCard />
    </>
  );
}

/** 扩展 › 插件管理。 */
export function TraePluginsSection() {
  return <PluginSection />;
}
