/**
 * 插件目录中心：内置 / 外部插件 + 平台 manifest 的统一管理视图。
 *
 * 对齐 cc-switch `PluginsPage` 的布局（来源筛选 + 搜索 + 逐条启停 + 排序），
 * 写操作走后端真实命令（list_plugins / set_plugin_enabled / set_plugin_order /
 * list_platform_manifests）；权限 / 信任裁决只展示，裁决结果以后端为准。
 */
import { useCallback, useMemo, useState } from "react";
import { toast } from "sonner";

import { asError } from "@/lib/api/client";
import {
  listPlatformManifests,
  listPlugins,
  setPluginEnabled,
  setPluginOrder,
} from "@/lib/api/config-center";
import type { PluginCatalogEntry } from "@/lib/types";
import { useAsyncData } from "../../../useAsyncData";
import { Icon, SectionCard } from "../../../ui";
import { Switch } from "../shared";

type SourceFilter = "all" | "bundled" | "external";

const SOURCE_LABEL: Record<PluginCatalogEntry["source"], string> = {
  bundled: "内置",
  external: "外部",
};

const LEVEL_LABEL: Record<PluginCatalogEntry["level"], string> = {
  official: "官方",
  community: "社区",
  experimental: "实验",
};

export function PluginsCenterPanel() {
  const plugins = useAsyncData(listPlugins);
  const manifests = useAsyncData(listPlatformManifests);
  const [filter, setFilter] = useState<SourceFilter>("all");
  const [query, setQuery] = useState("");
  const [busyId, setBusyId] = useState<string | null>(null);

  const reload = useCallback(() => {
    void plugins.reload();
  }, [plugins]);

  const orderedIds = useMemo(() => {
    const stateOrder = plugins.data?.state.order ?? [];
    const ids = new Set(plugins.data?.plugins.map((p) => p.id) ?? []);
    const known = stateOrder.filter((id) => ids.has(id));
    const rest = [...ids].filter((id) => !known.includes(id));
    return [...known, ...rest];
  }, [plugins.data]);

  const ordered = useMemo(
    () =>
      orderedIds
        .map((id) => plugins.data?.plugins.find((p) => p.id === id))
        .filter((p): p is PluginCatalogEntry => Boolean(p)),
    [orderedIds, plugins.data],
  );

  const visible = useMemo(() => {
    const q = query.trim().toLowerCase();
    return ordered.filter((p) => {
      if (filter !== "all" && p.source !== filter) return false;
      if (!q) return true;
      return [p.id, p.name, p.note ?? "", ...p.endpoints]
        .join("\n")
        .toLowerCase()
        .includes(q);
    });
  }, [ordered, filter, query]);

  async function toggle(entry: PluginCatalogEntry, next: boolean) {
    setBusyId(entry.id);
    try {
      await setPluginEnabled(entry.id, next);
      await plugins.reload();
      toast(next ? `已启用「${entry.name}」` : `已停用「${entry.name}」`);
    } catch (e) {
      toast(`操作失败：${asError(e)}`);
    } finally {
      setBusyId(null);
    }
  }

  async function move(entry: PluginCatalogEntry, direction: -1 | 1) {
    const next = [...orderedIds];
    const index = next.indexOf(entry.id);
    const target = index + direction;
    if (index < 0 || target < 0 || target >= next.length) return;
    [next[index], next[target]] = [next[target], next[index]];
    setBusyId(entry.id);
    try {
      await setPluginOrder(next);
      await plugins.reload();
    } catch (e) {
      toast(`排序失败：${asError(e)}`);
    } finally {
      setBusyId(null);
    }
  }

  const counts = useMemo(() => {
    const all = plugins.data?.plugins ?? [];
    return {
      all: all.length,
      bundled: all.filter((p) => p.source === "bundled").length,
      external: all.filter((p) => p.source === "external").length,
    };
  }, [plugins.data]);

  return (
    <div className="stack" data-role="config-plugins-center">
      <SectionCard
        title="插件"
        subtitle={`来自 list_plugins · 共 ${counts.all} 个（内置 ${counts.bundled} / 外部 ${counts.external}）`}
        actions={
          <>
            <div className="plugin-foot" style={{ gap: 6 }}>
              {(["all", "bundled", "external"] as SourceFilter[]).map((which) => (
                <button
                  key={which}
                  type="button"
                  role="tab"
                  aria-selected={filter === which}
                  className={`chip ${filter === which ? "info" : "outline"}`}
                  style={{ cursor: "pointer" }}
                  onClick={() => setFilter(which)}
                >
                  {which === "all" ? "全部" : SOURCE_LABEL[which]}
                </button>
              ))}
            </div>
            <input
              aria-label="搜索插件"
              placeholder="搜索名称 / 端点"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              style={{ maxWidth: 200 }}
            />
            <button type="button" className="btn sm ghost" onClick={reload}>
              <Icon name="refresh" size={13} /> 刷新
            </button>
          </>
        }
      >
        {plugins.loading ? <div className="notice">正在读取…</div> : null}
        {plugins.error ? <div className="notice bad" role="alert">读取失败：{plugins.error}</div> : null}
        {(plugins.data?.scanErrors ?? []).length > 0 ? (
          <div className="notice bad">
            扫描告警：{plugins.data?.scanErrors.join("；")}
          </div>
        ) : null}
        {plugins.data && visible.length === 0 ? (
          <div className="empty" style={{ padding: 18 }}>
            <p>当前筛选下没有插件。</p>
          </div>
        ) : null}
        {visible.length > 0 ? (
          <div className="tbl-wrap">
            <table className="tbl">
              <thead>
                <tr><th>名称</th><th>来源</th><th>等级 / 裁决</th><th>权限</th><th>端点</th><th>排序</th><th>启用</th></tr>
              </thead>
              <tbody>
                {visible.map((entry, index) => (
                  <tr key={entry.id}>
                    <td>
                      <b>{entry.name}</b>
                      <div className="tiny mono">{entry.id}</div>
                      {entry.note ? <div className="tiny" style={{ maxWidth: 220 }}>{entry.note}</div> : null}
                    </td>
                    <td><span className="chip outline">{SOURCE_LABEL[entry.source]}</span></td>
                    <td>
                      <span className={`chip ${entry.level === "official" ? "ok" : entry.level === "experimental" ? "warn" : "neutral"}`}>
                        {LEVEL_LABEL[entry.level]}
                      </span>
                      <div className="tiny">
                        信任：{entry.trusted ? "已信任" : "未裁决"} · {entry.decision}
                      </div>
                    </td>
                    <td className="tiny">
                      <PermBits entry={entry} />
                    </td>
                    <td className="mono tiny" style={{ maxWidth: 200, wordBreak: "break-all" }}>
                      {entry.endpoints.length ? entry.endpoints.join("、") : "—"}
                    </td>
                    <td className="nowrap">
                      <button type="button" className="btn sm ghost" aria-label="上移" disabled={index === 0 || busyId === entry.id} onClick={() => void move(entry, -1)}>
                        <Icon name="arrowUp" size={12} />
                      </button>
                      <button type="button" className="btn sm ghost" aria-label="下移" disabled={index === visible.length - 1 || busyId === entry.id} onClick={() => void move(entry, 1)}>
                        <Icon name="arrowDown" size={12} />
                      </button>
                    </td>
                    <td>
                      <Switch
                        on={entry.enabled}
                        label={`启用 ${entry.name}`}
                        disabled={busyId === entry.id}
                        onChange={() => void toggle(entry, !entry.enabled)}
                      />
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        ) : null}
      </SectionCard>

      <SectionCard title="平台 Manifest" subtitle="内置平台接入清单（只读；叠加本地覆写）">
        {manifests.loading ? <div className="notice">正在读取…</div> : null}
        {manifests.error ? <div className="notice bad" role="alert">读取失败：{manifests.error}</div> : null}
        {(manifests.data ?? []).length === 0 ? (
          <div className="tiny">暂无平台 manifest。</div>
        ) : (
          <div className="grid" style={{ gap: 10, gridTemplateColumns: "repeat(auto-fill, minmax(260px, 1fr))" }}>
            {(manifests.data ?? []).map((manifest) => (
              <div key={manifest.id} className="card" style={{ padding: 12 }}>
                <div className="plugin-foot">
                  <b>{manifest.displayName}</b>
                  <span className={`chip ${manifest.riskLevel === "high" ? "bad" : "outline"}`}>
                    {manifest.riskLevel ?? "未分级"}
                  </span>
                </div>
                <div className="tiny mono">{manifest.slug ?? manifest.id}</div>
                <div className="tiny" style={{ marginTop: 6 }}>
                  作用域：{manifest.scopes.join("、") || "—"}
                </div>
                <div className="tiny">能力：{manifest.capabilities.join("、") || "—"}</div>
                <div className="tiny">版本区间：
                  {manifest.compat.versions.min ?? "~"} ~ {manifest.compat.versions.max ?? "~"}
                </div>
              </div>
            ))}
          </div>
        )}
      </SectionCard>
    </div>
  );
}

function PermBits({ entry }: { entry: PluginCatalogEntry }) {
  const bits: string[] = [];
  if (entry.permissions.readConfig) bits.push("读配置");
  if (entry.permissions.writeConfig) bits.push("写配置");
  if (entry.permissions.switchAccount) bits.push("切号");
  if (entry.permissions.checkin) bits.push("签到");
  if (entry.permissions.settings) bits.push("设置");
  if (entry.permissions.gatewayBody) bits.push("网关 Body");
  if (entry.permissions.gatewayStream) bits.push("网关流");
  if (entry.permissions.network?.length) bits.push(`网络 ${entry.permissions.network.length}`);
  if (!bits.length) return <span className="tiny">—</span>;
  return <>{bits.map((bit) => <span key={bit} className="chip outline" style={{ marginRight: 4 }}>{bit}</span>)}</>;
}
