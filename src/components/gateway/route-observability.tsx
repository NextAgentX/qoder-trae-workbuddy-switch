/**
 * 路由观测看板（方向 C3）。
 *
 * 所有数值由请求日志（账本）在前端**复算**，与后端 `gateway::observability` 同口径：
 * 成功率、failover 占比、TTFB P50 / P95、缓存命中率。无样本时比率 / 延迟一律显示「—」，
 * 不回落 0（0 是「确实为 0」，读不到是「不知道」）。
 */

import { Activity } from "lucide-react";

import { useT } from "@/lib/i18n";
import {
  aggregateRouteMetrics,
  formatMs,
  formatRate,
} from "@/lib/route-metrics";
import { cn } from "@/lib/utils";
import type { TranslationKey } from "@/locales/zh";
import { compactTokens } from "@/components/usage/format";
import { useGatewayStore } from "@/stores/gateway";

interface Tile {
  labelKey: TranslationKey;
  value: string;
}

export function RouteObservability({ className }: { className?: string }) {
  const t = useT();
  const logs = useGatewayStore((s) => s.logs);
  const metrics = aggregateRouteMetrics(logs);
  const empty = metrics.sampleCount === 0;

  const tiles: Tile[] = [
    {
      labelKey: "wbStats.routeObservability.successRate",
      value: empty ? "—" : formatRate(metrics.successRate),
    },
    {
      labelKey: "wbStats.routeObservability.failoverRate",
      value: empty ? "—" : formatRate(metrics.failoverRate),
    },
    {
      labelKey: "wbStats.routeObservability.ttftP50",
      value: formatMs(metrics.ttftP50Ms),
    },
    {
      labelKey: "wbStats.routeObservability.ttftP95",
      value: formatMs(metrics.ttftP95Ms),
    },
    {
      labelKey: "wbStats.routeObservability.cacheHitRate",
      value: empty ? "—" : formatRate(metrics.cacheHitRate),
    },
    {
      labelKey: "wbStats.routeObservability.promptTokens",
      value: empty ? "—" : compactTokens(metrics.promptTokens),
    },
    {
      labelKey: "wbStats.routeObservability.completionTokens",
      value: empty ? "—" : compactTokens(metrics.completionTokens),
    },
    {
      labelKey: "wbStats.routeObservability.cachedTokens",
      value: empty ? "—" : compactTokens(metrics.cachedTokens),
    },
  ];

  return (
    <section className={cn("space-y-2", className)} data-act="route-observability">
      <div className="flex items-center gap-2">
        <Activity className="size-4 text-muted-foreground" />
        <h3 className="text-sm font-semibold">
          {t("wbStats.routeObservability.title")}
        </h3>
        <span className="text-xs text-muted-foreground">
          {t("wbStats.routeObservability.sampleCount", {
            n: metrics.sampleCount,
          })}
        </span>
      </div>
      <div className="grid grid-cols-3 gap-2 sm:grid-cols-5">
        {tiles.map((tile) => (
          <div
            key={tile.labelKey}
            className="rounded-md border border-border px-3 py-2"
          >
            <p className="text-[11px] text-muted-foreground">{t(tile.labelKey)}</p>
            <p className="text-sm font-medium tabular-nums">{tile.value}</p>
          </div>
        ))}
      </div>
      {empty && (
        <p className="text-xs text-muted-foreground">
          {t("wbStats.routeObservability.emptyHint")}
        </p>
      )}
    </section>
  );
}
