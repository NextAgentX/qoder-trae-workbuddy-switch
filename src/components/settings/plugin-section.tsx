/**
 * 「插件管理」分区（R4 · 设置页）。
 *
 * 展示内置 + 外部插件目录：来源、分级、信任 / 钉扎、启用开关、排序，以及
 * `scanErrors`（外部清单解析失败）与 `loadError`（状态文件损坏）两类损坏提示。
 *
 * ## 诚实边界（与后端 E3 裁决同口径）
 *
 * - 未信任 / 钉扎不符 / 权限未声明 / 端点不在白名单 ⇒ 显式标注阻断原因，不渲染成「正常」；
 * - 外部插件出厂停用，必须用户显式启用才进入加载裁决；启用只是越过启用门，仍须过信任门；
 * - 本视图只读目录 + 两个受控写（启停 / 排序），不提供脚本执行面。
 */

import { useCallback, useEffect, useState } from "react";
import { ChevronDown, ChevronUp, RefreshCw, ShieldCheck, ShieldX, Boxes } from "lucide-react";
import { toast } from "sonner";

import { Alert, AlertDescription } from "@/components/ui/alert";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { Switch } from "@/components/ui/switch";
import { SettingsGroup } from "@/components/settings-primitives";
import * as api from "@/lib/api";
import { orderWithMove, pluginDecisionTone, shortSha256 } from "@/lib/plugins";
import { useT } from "@/lib/i18n";
import type { PluginCatalog, PluginCatalogEntry } from "@/lib/types";

/** 裁决语气 → 徽标变体。 */
const DECISION_BADGE: Record<"ok" | "muted" | "blocked", "default" | "secondary" | "destructive"> = {
  ok: "default",
  muted: "secondary",
  blocked: "destructive",
};

/** 已声明权限的展示键（与后端 `PluginPermissions` 逐字段对齐）。 */
const PERMISSION_KEYS: ReadonlyArray<{ key: "readConfig" | "writeConfig" | "switchAccount" | "checkin"; label: string }> = [
  { key: "readConfig", label: "plugins.permission.readConfig" },
  { key: "writeConfig", label: "plugins.permission.writeConfig" },
  { key: "switchAccount", label: "plugins.permission.switchAccount" },
  { key: "checkin", label: "plugins.permission.checkin" },
];

function DecisionBadge({ decision }: { decision: string }) {
  const t = useT();
  const tone = pluginDecisionTone(decision);
  return (
    <Badge variant={DECISION_BADGE[tone]}>
      {t(`plugins.decision.${decision}` as never)}
    </Badge>
  );
}

function PluginRow({
  entry,
  index,
  total,
  onToggle,
  onMove,
  busy,
}: {
  entry: PluginCatalogEntry;
  index: number;
  total: number;
  onToggle: (enabled: boolean) => void;
  onMove: (direction: "up" | "down") => void;
  busy: boolean;
}) {
  const t = useT();
  const hash = shortSha256(entry.sha256);
  const declaredPermissions = PERMISSION_KEYS.filter(({ key }) => entry.permissions[key]);

  return (
    <div className="border-b border-border px-4 py-3.5 last:border-b-0">
      <div className="flex min-w-0 items-start justify-between gap-3">
        <div className="min-w-0">
          <div className="flex flex-wrap items-center gap-2">
            <span className="text-[12.5px] font-[550] leading-4">{entry.name}</span>
            <Badge variant="outline">
              {t(`plugins.source.${entry.source}` as never)}
            </Badge>
            <Badge variant="outline">
              {t(`plugins.level.${entry.level}` as never)}
            </Badge>
            <DecisionBadge decision={entry.decision} />
          </div>
          <p className="mt-1 font-mono text-[11px] text-muted-foreground">{entry.id}</p>
          {entry.note && <p className="mt-1 text-[11.5px] leading-4 text-muted-foreground">{entry.note}</p>}
        </div>
        <div className="flex shrink-0 items-center gap-1">
          <Button
            type="button"
            variant="ghost"
            size="icon"
            aria-label={t("plugins.moveUp")}
            disabled={index === 0 || busy}
            onClick={() => onMove("up")}
          >
            <ChevronUp className="size-4" />
          </Button>
          <Button
            type="button"
            variant="ghost"
            size="icon"
            aria-label={t("plugins.moveDown")}
            disabled={index === total - 1 || busy}
            onClick={() => onMove("down")}
          >
            <ChevronDown className="size-4" />
          </Button>
        </div>
      </div>

      <div className="mt-2 flex flex-wrap items-center gap-1.5">
        {entry.trusted ? (
          <Badge variant="secondary">
            <ShieldCheck className="mr-1 size-3" />
            {t("plugins.trust.trusted")}
          </Badge>
        ) : (
          <Badge variant="secondary">
            <ShieldX className="mr-1 size-3" />
            {t("plugins.trust.untrusted")}
          </Badge>
        )}
        {hash && <code className="rounded border border-border bg-muted/40 px-1.5 py-0.5 font-mono text-[11px] text-muted-foreground">{hash}</code>}
      </div>

      {declaredPermissions.length > 0 && (
        <div className="mt-2 flex flex-wrap gap-1.5">
          {declaredPermissions.map(({ key, label }) => (
            <Badge key={key} variant="outline">
              {t(label as never)}
            </Badge>
          ))}
        </div>
      )}

      <div className="mt-3 flex items-center justify-between gap-3">
        <span className="text-[11.5px] text-muted-foreground">
          {entry.endpoints.length > 0 ? entry.endpoints.join(" · ") : t("plugins.endpoints.none")}
        </span>
        <Switch
          id={`plugin-enabled-${entry.id}`}
          checked={entry.enabled}
          disabled={busy}
          onCheckedChange={(value) => onToggle(value)}
        />
      </div>
    </div>
  );
}

export function PluginSection() {
  const t = useT();
  const [catalog, setCatalog] = useState<PluginCatalog | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      setCatalog(await api.listPlugins());
    } catch (e) {
      setError(api.asError(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const toggle = useCallback(
    async (entry: PluginCatalogEntry, enabled: boolean) => {
      setBusyId(entry.id);
      try {
        await api.setPluginEnabled(entry.id, enabled);
        setCatalog((prev) =>
          prev
            ? {
                ...prev,
                plugins: prev.plugins.map((p) => (p.id === entry.id ? { ...p, enabled } : p)),
              }
            : prev,
        );
      } catch (e) {
        toast.error(api.asError(e));
      } finally {
        setBusyId(null);
      }
    },
    [],
  );

  const move = useCallback(async (entry: PluginCatalogEntry, direction: "up" | "down") => {
    if (!catalog) return;
    setBusyId(entry.id);
    try {
      await api.setPluginOrder(orderWithMove(catalog.plugins, entry.id, direction));
      await load();
    } catch (e) {
      toast.error(api.asError(e));
    } finally {
      setBusyId(null);
    }
  }, [catalog, load]);

  return (
    <SettingsGroup id="plugins-section" title={t("plugins.section.title")}>
      <div className="px-4 py-3 text-[11.5px] leading-4 text-muted-foreground">
        {t("plugins.section.description")}
      </div>

      {catalog?.loadError && (
        <Alert variant="destructive" className="mx-4 mb-2">
          <AlertDescription>{t("plugins.loadError.title")}：{catalog.loadError}</AlertDescription>
        </Alert>
      )}

      {catalog && catalog.scanErrors.length > 0 && (
        <Alert variant="destructive" className="mx-4 mb-2">
          <AlertDescription>
            {t("plugins.scanErrors.title")}
            <ul className="mt-1 list-disc pl-4">
              {catalog.scanErrors.map((item) => (
                <li key={item}>{item}</li>
              ))}
            </ul>
          </AlertDescription>
        </Alert>
      )}

      {error && (
        <Alert variant="destructive" className="mx-4 mb-2">
          <AlertDescription>{t("plugins.error.loadFail")}：{error}</AlertDescription>
        </Alert>
      )}

      {loading && !catalog ? (
        <div className="flex flex-col gap-3 px-4 py-4">
          <Skeleton className="h-16 w-full" />
          <Skeleton className="h-16 w-full" />
        </div>
      ) : catalog && catalog.plugins.length === 0 ? (
        <div className="flex flex-col items-center gap-2 px-4 py-8 text-center">
          <Boxes className="size-5 text-muted-foreground" />
          <p className="text-[12.5px] font-[550]">{t("plugins.empty.title")}</p>
          <p className="text-[11.5px] text-muted-foreground">{t("plugins.empty.description")}</p>
        </div>
      ) : (
        catalog?.plugins.map((entry, index) => (
          <PluginRow
            key={entry.id}
            entry={entry}
            index={index}
            total={catalog.plugins.length}
            busy={busyId === entry.id}
            onToggle={(enabled) => void toggle(entry, enabled)}
            onMove={(direction) => void move(entry, direction)}
          />
        ))
      )}

      <div className="flex justify-end px-4 py-3">
        <Button type="button" variant="outline" size="sm" onClick={() => void load()}>
          <RefreshCw className="mr-1.5 size-3.5" />
          {t("plugins.refresh")}
        </Button>
      </div>
    </SettingsGroup>
  );
}
