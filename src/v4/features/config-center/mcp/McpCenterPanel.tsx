/**
 * MCP 服务器中心 —— 移植 cc-switch `UnifiedMcpPanel`。
 *
 * 服务器 × 客户端矩阵（列头可一键批量启停 / 单元格逐项开关）+ 搜索 + 未管理发现导入横幅 +
 * 写入失败重试横幅 + 不可读条目清理 + 行操作（测试 / 复制 JSON / 编辑 / 删除）+ 新增 / 编辑抽屉。
 * 数据与写操作全部走 `mcp_center_*` 真实命令；样式沿用本仓 v4 Rhea 体系。
 */
import { useCallback, useEffect, useMemo, useState, type CSSProperties } from "react";
import { toast } from "sonner";

import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { asError } from "@/lib/api/client";
import { openReleaseUrl } from "@/lib/update";
import {
  mcpCenterCheck,
  mcpCenterDelete,
  mcpCenterDeleteUnreadable,
  mcpCenterIgnore,
  mcpCenterImport,
  mcpCenterList,
  mcpCenterResync,
  mcpCenterToggleApp,
  type McpAppKey,
  type McpCenterServer,
  type McpConnectivityResult,
  type McpSyncOutcome,
} from "@/lib/api/center";
import { useAsyncData } from "../../../useAsyncData";
import { Chip, EmptyState, Icon, SectionCard } from "../../../ui";
import { ClientMatrixHead, Switch } from "../shared";
import { McpServerDialog } from "./McpServerDialog";
import { summaryOfSpec } from "./mcpDraft";

const CONNECTIVITY_LABEL: Record<string, { text: string; tone: "ok" | "warn" | "bad" }> = {
  connected: { text: "已连接", tone: "ok" },
  authRequired: { text: "需要认证", tone: "warn" },
  failed: { text: "连接失败", tone: "bad" },
};

function failedOnly(outcomes: McpSyncOutcome[]): McpSyncOutcome[] {
  return outcomes.filter((item) => !item.ok);
}

function groupFailures(outcomes: McpSyncOutcome[]) {
  const groups = new Map<string, Set<string>>();
  for (const item of outcomes) {
    const reason = item.error || "未返回错误详情";
    const labels = groups.get(reason) ?? new Set<string>();
    labels.add(item.label);
    groups.set(reason, labels);
  }
  return Array.from(groups);
}

export function McpCenterPanel() {
  const view = useAsyncData(mcpCenterList);
  // 刷新失败时 useAsyncData 保留上次结果，不能再从旧发现项发起写入。
  const data = view.error ? null : view.data;
  const [query, setQuery] = useState("");
  const [client, setClient] = useState<string>();
  const [compact, setCompact] = useState(() => window.innerWidth <= 1024);
  useEffect(() => {
    const resize = () => setCompact(window.innerWidth <= 1024);
    window.addEventListener("resize", resize);
    return () => window.removeEventListener("resize", resize);
  }, []);
  const [editor, setEditor] = useState<{ open: boolean; initial: McpCenterServer | null }>({
    open: false,
    initial: null,
  });
  const [busy, setBusy] = useState<string | null>(null);
  const [busyCell, setBusyCell] = useState<string | null>(null);
  const [resyncing, setResyncing] = useState(false);
  const [failures, setFailures] = useState<McpSyncOutcome[]>([]);
  const [writeError, setWriteError] = useState("");
  const [connectivity, setConnectivity] = useState<Record<string, McpConnectivityResult>>({});
  const [checking, setChecking] = useState<Record<string, boolean>>({});
  const [checkingAll, setCheckingAll] = useState(false);
  const [discoveryOpen, setDiscoveryOpen] = useState(false);
  const [pathsOpen, setPathsOpen] = useState(false);
  const [importing, setImporting] = useState(false);

  const servers = data?.servers ?? [];
  const appInfos = data?.appInfos ?? [];
  const selected = appInfos.find((info) => info.app === client) ?? (compact && client !== "all" ? appInfos[0] : undefined);
  const columns = selected ? [selected] : appInfos;
  const discovered = data?.discovery.servers ?? [];
  const failedApps = data?.discovery.failedApps ?? [];
  const unreadable = data?.unreadable ?? [];

  const reload = useCallback(async () => {
    await view.reload();
  }, [view]);

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return servers;
    return servers.filter((server) =>
      [server.id, server.name, server.description ?? "", server.tags.join(" "), summaryOfSpec(server.server)]
        .join("\n")
        .toLowerCase()
        .includes(q),
    );
  }, [servers, query]);

  function labelOf(app: string): string {
    return appInfos.find((info) => info.app === app)?.label ?? app;
  }

  async function handleToggle(server: McpCenterServer, app: McpAppKey, enabled: boolean) {
    const cellKey = `${server.id}:${app}`;
    setWriteError("");
    setBusyCell(cellKey);
    try {
      await mcpCenterToggleApp(server.id, app, enabled);
      await reload();
    } catch (e) {
      setWriteError(`${server.name} · ${labelOf(app)} 切换失败：${asError(e)}`);
    } finally {
      setBusyCell(null);
    }
  }

  async function handleColumnToggle(app: McpAppKey, label: string, enable: boolean) {
    const targets = servers.filter((server) => Boolean(server.apps[app]) !== enable);
    if (targets.length === 0) return;
    setBusyCell(`column:${app}`);
    setWriteError("");
    const failed: string[] = [];
    for (const server of targets) {
      try {
        await mcpCenterToggleApp(server.id, app, enable);
      } catch (e) {
        failed.push(`${server.name}：${asError(e)}`);
      }
    }
    await reload();
    setBusyCell(null);
    if (failed.length > 0) {
      setWriteError(`${label}：${failed.length} 个服务器切换失败\n${failed.join("\n")}`);
    } else {
      toast(enable ? `已在 ${label} 启用 ${targets.length} 个服务器` : `已在 ${label} 停用 ${targets.length} 个服务器`);
    }
  }

  async function handleDelete(server: McpCenterServer) {
    const labels = appInfos.filter((info) => server.apps[info.app as McpAppKey]).map((info) => info.label);
    const note = labels.length > 0 ? `\n同时会从 ${labels.join("、")} 中移除该服务器。` : "";
    if (!window.confirm(`确认删除 MCP 服务器「${server.name}」？${note}`)) return;
    setBusy(server.id);
    try {
      const outcomes = await mcpCenterDelete(server.id);
      const failed = failedOnly(outcomes);
      if (failed.length > 0) {
        setFailures((prev) => [...failedOnly(prev), ...failed]);
        toast(`已从中心库删除，但有 ${failed.length} 个客户端移除失败`);
      } else {
        toast("MCP 服务器已删除");
      }
      await reload();
    } catch (e) {
      toast(`删除失败：${asError(e)}`);
    } finally {
      setBusy(null);
    }
  }

  async function handleCopy(server: McpCenterServer) {
    try {
      await navigator.clipboard.writeText(JSON.stringify(server.server, null, 2));
      toast(`已复制「${server.name}」的 JSON 配置`);
    } catch (e) {
      toast(`复制失败：${asError(e)}`);
    }
  }

  async function handleCheck(server: McpCenterServer) {
    setChecking((prev) => ({ ...prev, [server.id]: true }));
    try {
      const results = await mcpCenterCheck([server.id]);
      const result = results.find((item) => item.serverId === server.id) ?? results[0];
      if (result) {
        setConnectivity((prev) => ({ ...prev, [server.id]: result }));
      } else {
        toast("未收到测试结果");
      }
    } catch (e) {
      toast(`连接测试失败：${asError(e)}`);
    } finally {
      setChecking((prev) => {
        const next = { ...prev };
        delete next[server.id];
        return next;
      });
    }
  }

  /** 测试全部可见服务器（对应 cc-switch `useMcpConnectivity` 批量检查）。 */
  async function handleCheckAll() {
    const ids = filtered.map((server) => server.id);
    if (ids.length === 0 || checkingAll) return;
    setCheckingAll(true);
    setChecking((prev) => {
      const next = { ...prev };
      for (const id of ids) next[id] = true;
      return next;
    });
    try {
      const results = await mcpCenterCheck(ids);
      setConnectivity((prev) => {
        const next = { ...prev };
        for (const result of results) next[result.serverId] = result;
        return next;
      });
      const failed = results.filter((item) => item.status === "failed").length;
      const auth = results.filter((item) => item.status === "authRequired").length;
      const ok = results.filter((item) => item.status === "connected").length;
      if (results.length === 0) toast("未收到测试结果");
      else if (failed > 0) toast(`连接测试：${ok} 个已连接，${auth} 个需要认证，${failed} 个失败`);
      else toast(`连接测试：${ok} 个已连接${auth > 0 ? `，${auth} 个需要认证` : ""}`);
    } catch (e) {
      toast(`批量测试失败：${asError(e)}`);
    } finally {
      setChecking((prev) => {
        const next = { ...prev };
        for (const id of ids) delete next[id];
        return next;
      });
      setCheckingAll(false);
    }
  }

  /** 打开该服务器的文档或主页（优先 docs，其次 homepage）。 */
  async function handleOpenDocs(server: McpCenterServer) {
    const url = server.docs || server.homepage;
    if (!url) return;
    try {
      await openReleaseUrl(url);
    } catch (e) {
      toast(`打开链接失败：${asError(e)}`);
    }
  }

  /** 行级「全部启用 / 全部停用」：对该服务器所有可用客户端逐个切换。 */
  async function handleRowAll(server: McpCenterServer, enabled: boolean) {
    const targets = appInfos.filter((info) => info.available).map((info) => info.app as McpAppKey);
    if (targets.length === 0) return;
    setBusy(`row:${server.id}`);
    setWriteError("");
    const failures: string[] = [];
    for (const app of targets) {
      if (Boolean(server.apps[app]) === enabled) continue;
      try {
        await mcpCenterToggleApp(server.id, app, enabled);
      } catch (e) {
        failures.push(`${labelOf(app)}：${asError(e)}`);
      }
    }
    await reload();
    setBusy(null);
    if (failures.length > 0) setWriteError(`${enabled ? "启用" : "停用"}「${server.name}」部分失败：\n${failures.join("\n")}`);
    else toast(`${enabled ? "已启用" : "已停用"}「${server.name}」的全部可用客户端`);
  }

  async function handleResync(apps?: string[]) {
    setResyncing(true);
    setWriteError("");
    try {
      const outcomes = await mcpCenterResync(apps);
      const failed = failedOnly(outcomes);
      setFailures(failed);
      await reload();
      if (failed.length > 0) {
        toast(`重新同步：${failed.length} 个客户端写入失败`);
      } else {
        toast(`已重新同步到 ${outcomes.length} 个客户端`);
      }
    } catch (e) {
      setWriteError(`重新同步失败：${asError(e)}`);
    } finally {
      setResyncing(false);
    }
  }

  async function handleImport(ids?: string[]) {
    setImporting(true);
    try {
      const result = await mcpCenterImport(ids);
      await reload();
      const summary = `已导入 ${result.imported} 个 MCP 服务器`;
      if (result.failures.length > 0) {
        toast(`${summary}，${result.failures.length} 个失败：${result.failures.join("；")}`);
      } else {
        toast(summary);
      }
    } catch (e) {
      toast(`导入失败：${asError(e)}`);
    } finally {
      setImporting(false);
    }
  }

  async function handleIgnore(ids: string[]) {
    try {
      await mcpCenterIgnore(ids);
      await reload();
      toast(`已忽略 ${ids.length} 个发现项`);
    } catch (e) {
      toast(`忽略失败：${asError(e)}`);
    }
  }

  async function handleDeleteUnreadable(id: string, error: string) {
    if (!window.confirm(`确认删除不可读条目「${id}」？\n${error}`)) return;
    setBusy(`unreadable:${id}`);
    try {
      await mcpCenterDeleteUnreadable(id);
      await reload();
      toast("不可读条目已删除");
    } catch (e) {
      toast(`删除失败：${asError(e)}`);
    } finally {
      setBusy(null);
    }
  }

  async function handleSaved() {
    await reload();
  }

  function handleOpenEditor(initial: McpCenterServer | null) {
    setEditor({ open: true, initial });
  }

  return (
    <div className="stack" data-role="mcp-center-panel">
      <SectionCard
        title="MCP 服务器"
        subtitle="一份中心库，按客户端矩阵写入各自的原生配置"
        actions={
          <>
            <button type="button" className="btn sm" disabled={resyncing || view.loading || !!view.error} data-write="" onClick={() => void handleResync()}>
              <Icon name="refresh" size={13} /> {resyncing ? "同步中…" : "重新同步"}
            </button>
            <button type="button" className="btn sm" disabled={!data} data-write="" onClick={() => handleOpenEditor(null)}>
              <Icon name="plus" size={13} /> 添加服务器
            </button>
          </>
        }
      >
        <div className="toolbar" style={{ marginBottom: 10 }}>
          <div className="search-input" style={{ width: 280 }}>
            <Icon name="search" size={13} />
            <input
              type="search"
              value={query}
              placeholder="搜索名称 / ID / 描述 / 标签 / 命令"
              aria-label="搜索 MCP 服务器"
              onChange={(e) => setQuery(e.target.value)}
            />
          </div>
          {appInfos.length > 0 && (
            <Select value={selected?.app ?? "all"} onValueChange={setClient}>
              <SelectTrigger size="sm" aria-label="筛选矩阵客户端"><SelectValue /></SelectTrigger>
              <SelectContent>
                <SelectItem value="all">全部客户端</SelectItem>
                {appInfos.map((info) => (
                  <SelectItem key={info.app} value={info.app}>{info.label}</SelectItem>
                ))}
              </SelectContent>
            </Select>
          )}
          {data && (
            <span className="tiny">
              共 {servers.length} 个服务器 · {appInfos.length} 个客户端
            </span>
          )}
          <span className="grow" />
          <button
            type="button"
            className="btn sm"
            disabled={filtered.length === 0 || checkingAll}
            data-role="mcp-check-all"
            onClick={() => void handleCheckAll()}
          >
            <Icon name="wifi" size={13} /> {checkingAll ? "测试中…" : "测试全部"}
          </button>
        </div>

        {discovered.length + failedApps.length > 0 ? (
          <div className="notice warn" data-role="mcp-discovery-banner" style={{ marginBottom: 10 }}>
            <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
              <b>本机各客户端里有 {discovered.length} 个 MCP 服务器尚未纳入管理</b>
              {failedApps.length > 0 ? (
                <span className="tiny">（{failedApps.map((item) => labelOf(item.app)).join("、")} 读取失败）</span>
              ) : null}
              <span className="grow" />
              <button type="button" className="btn sm ghost" onClick={() => setDiscoveryOpen((v) => !v)}>
                {discoveryOpen ? "收起" : "查看"}
              </button>
              <button type="button" className="btn sm" data-write="" disabled={importing || discovered.length === 0} onClick={() => void handleImport()}>
                {importing ? "导入中…" : "全部导入"}
              </button>
              <button
                type="button"
                className="btn sm ghost"
                data-write=""
                disabled={discovered.length === 0}
                onClick={() => void handleIgnore(discovered.map((item) => item.id))}
              >
                忽略全部
              </button>
            </div>
            {failedApps.length > 0 ? (
              <div className="tiny" style={{ marginTop: 4 }}>
                {failedApps.map((item) => `${labelOf(item.app)}：${item.error}`).join("；")}
              </div>
            ) : null}
            {discoveryOpen ? (
              <div style={{ marginTop: 8 }} className="stack">
                {discovered.map((item) => (
                  <div key={item.id} className="kv" style={{ padding: "6px 0" }}>
                    <span className="mono" style={{ fontWeight: 600 }}>{item.id}</span>
                    <span style={{ display: "flex", gap: 4, flexWrap: "wrap" }}>
                      {item.apps.map((app) => (
                        <Chip key={app} outline>{labelOf(app)}</Chip>
                      ))}
                    </span>
                    <span style={{ marginLeft: "auto", display: "flex", gap: 6 }}>
                      <button type="button" className="btn sm" data-write="" disabled={importing} onClick={() => void handleImport([item.id])}>
                        导入
                      </button>
                      <button type="button" className="btn sm ghost" data-write="" onClick={() => void handleIgnore([item.id])}>
                        忽略
                      </button>
                    </span>
                  </div>
                ))}
              </div>
            ) : null}
          </div>
        ) : null}

        {writeError && (
          <div className="notice bad" role="alert" style={{ marginBottom: 10, overflowWrap: "anywhere", whiteSpace: "pre-wrap" }}>
            {writeError}
          </div>
        )}
        {failures.length > 0 ? (
          <div className="notice bad" role="alert" data-role="mcp-failure-banner" style={{ marginBottom: 10, overflowWrap: "anywhere" }}>
            <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
              <b>有 {failures.length} 个客户端写入失败</b>
              <span className="grow" />
              <button
                type="button"
                className="btn sm"
                data-write=""
                disabled={resyncing || view.loading || !!view.error}
                onClick={() => void handleResync(Array.from(new Set(failures.map((item) => item.app))))}
              >
                <Icon name="refresh" size={12} /> 重试
              </button>
              <button type="button" className="btn sm ghost" onClick={() => setFailures([])}>
                关闭
              </button>
            </div>
            {groupFailures(failures).map(([reason, labels]) => (
              <div key={reason} style={{ whiteSpace: "pre-wrap" }}>{Array.from(labels).join("、")}：{reason}</div>
            ))}
          </div>
        ) : null}

        {unreadable.length > 0 ? (
          <div className="notice warn" data-role="mcp-unreadable-banner" style={{ marginBottom: 10 }}>
            <b>中心库里有 {unreadable.length} 个不可读条目（无法解析，只能删除）</b>
            <div className="stack" style={{ marginTop: 6 }}>
              {unreadable.map((item) => (
                <div key={item.id} className="kv" style={{ padding: "6px 0" }}>
                  <span className="mono" style={{ fontWeight: 600 }}>{item.id}</span>
                  <span className="tiny" style={{ minWidth: 0, wordBreak: "break-word" }}>{item.error}</span>
                  <button
                    type="button"
                    className="btn sm danger"
                    style={{ marginLeft: "auto" }}
                    data-write=""
                    disabled={busy === `unreadable:${item.id}`}
                    onClick={() => void handleDeleteUnreadable(item.id, item.error)}
                  >
                    <Icon name="trash" size={12} /> 删除
                  </button>
                </div>
              ))}
            </div>
          </div>
        ) : null}

        {view.error ? (
          <div className="notice bad" role="alert" data-role="mcp-load-error" style={{ overflowWrap: "anywhere" }}>
            <b>读取 MCP 中心失败</b>
            <div className="tiny" style={{ marginTop: 4 }}>{view.error}</div>
            <button type="button" className="btn sm" style={{ marginTop: 8 }} onClick={() => void reload()}>
              重试
            </button>
          </div>
        ) : view.loading && !data ? (
          <div className="tiny" style={{ padding: "18px 4px" }}>正在读取 MCP 中心…</div>
        ) : servers.length === 0 ? (
          <EmptyState
            icon="server"
            title="还没有 MCP 服务器"
            desc="添加一个 stdio 或 HTTP / SSE 服务器，再勾选要启用的客户端；保存时会写入各自的原生配置。"
            action={
              <button type="button" className="btn" onClick={() => handleOpenEditor(null)}>
                <Icon name="plus" size={13} /> 添加服务器
              </button>
            }
          />
        ) : filtered.length === 0 ? (
          <EmptyState icon="search" title="没有匹配的服务器" desc={`没有名称 / ID / 描述包含「${query.trim()}」的服务器。`} />
        ) : (
          <div className="tbl-wrap">
            <table
              className="tbl mx-table"
              data-role="mcp-matrix-table"
              style={{ "--mx-cols": columns.length } as CSSProperties}
            >
              <thead>
                <tr>
                  <th className="mx-server">服务器</th>
                  {columns.map((info) => {
                    const app = info.app as McpAppKey;
                    const enabledCount = servers.filter((server) => server.apps[app]).length;
                    return (
                      <ClientMatrixHead
                        key={info.app}
                        app={info.app}
                        label={info.label}
                        path={info.path}
                        available={info.available}
                        enabledCount={enabledCount}
                        total={servers.length}
                        busy={busyCell === `column:${app}`}
                        onToggle={() => void handleColumnToggle(app, info.label, enabledCount < servers.length)}
                      />
                    );
                  })}
                  <th className="mx-actions">操作</th>
                </tr>
              </thead>
              <tbody>
                {filtered.map((server) => {
                  const conn = connectivity[server.id];
                  const connMeta = conn ? CONNECTIVITY_LABEL[conn.status] : null;
                  const isChecking = Boolean(checking[server.id]);
                  return (
                    <tr key={server.id} data-server-id={server.id}>
                      <td className="mx-server">
                        <div className="mw-title">
                          {server.name}
                          {connMeta ? (
                            <span title={conn?.detail ?? undefined}>
                              <Chip tone={connMeta.tone}>{connMeta.text}</Chip>
                            </span>
                          ) : null}
                          {server.tags.map((tag) => (
                            <span key={tag} className="kind">{tag}</span>
                          ))}
                        </div>
                        <div className="mw-id">{server.id}</div>
                        {server.description ? <div className="mw-desc">{server.description}</div> : null}
                        <div className="tiny mono" style={{ marginTop: 2, wordBreak: "break-all" }}>
                          {summaryOfSpec(server.server)}
                        </div>
                        {conn?.detail ? <div className="tiny" style={{ marginTop: 2 }}>{conn.detail}</div> : null}
                      </td>
                      {columns.map((info) => {
                        const app = info.app as McpAppKey;
                        const cellKey = `${server.id}:${app}`;
                        return (
                          <td key={info.app} className="mx-cell">
                            <Switch
                              on={Boolean(server.apps[app])}
                              label={`${server.name} · ${info.label}`}
                              disabled={!info.available || busyCell === cellKey || busyCell === `column:${app}`}
                              onChange={() => void handleToggle(server, app, !server.apps[app])}
                            />
                          </td>
                        );
                      })}
                      <td className="mx-actions">
                        <div className="mx-actions-row">
                        <button
                          type="button"
                          className="btn sm ghost"
                          title="测试连通性"
                          aria-label={`测试 ${server.name}`}
                          disabled={isChecking}
                          onClick={() => void handleCheck(server)}
                        >
                          <Icon name="wifi" size={13} />
                        </button>
                        <button
                          type="button"
                          className="btn sm ghost"
                          title="复制 JSON 配置"
                          aria-label={`复制 ${server.name} 的 JSON`}
                          onClick={() => void handleCopy(server)}
                        >
                          <Icon name="copy" size={13} />
                        </button>
                        {server.docs || server.homepage ? (
                          <button
                            type="button"
                            className="btn sm ghost"
                            title={server.docs ? "打开文档" : "打开主页"}
                            aria-label={`打开 ${server.name} 的文档`}
                            onClick={() => void handleOpenDocs(server)}
                          >
                            <Icon name="external" size={13} />
                          </button>
                        ) : null}
                        <button
                          type="button"
                          className="btn sm ghost"
                          title="对该服务器的全部可用客户端启用 / 停用"
                          aria-label={`全部启用或停用 ${server.name}`}
                          disabled={busy === `row:${server.id}`}
                          data-write=""
                          onClick={() => {
                            const availableApps = appInfos.filter((info) => info.available);
                            const allOn =
                              availableApps.length > 0 &&
                              availableApps.every((info) => Boolean(server.apps[info.app as McpAppKey]));
                            void handleRowAll(server, !allOn);
                          }}
                        >
                          <Icon name="layers" size={13} />
                        </button>
                        <button
                          type="button"
                          className="btn sm ghost"
                          title="编辑"
                          aria-label={`编辑 ${server.name}`}
                          data-write=""
                          onClick={() => handleOpenEditor(server)}
                        >
                          <Icon name="settings2" size={13} />
                        </button>
                        <button
                          type="button"
                          className="btn sm ghost"
                          title="删除"
                          aria-label={`删除 ${server.name}`}
                          disabled={busy === server.id}
                          data-write=""
                          onClick={() => void handleDelete(server)}
                        >
                          <Icon name="trash" size={13} />
                        </button>
                        </div>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        )}

        {appInfos.length > 0 ? (
          <div className="mx-paths" data-role="mcp-config-paths">
            <button
              type="button"
              className="mx-paths-toggle"
              aria-expanded={pathsOpen}
              onClick={() => setPathsOpen((v) => !v)}
            >
              <Icon name={pathsOpen ? "chevronDown" : "chevronRight"} size={12} />
              各客户端配置位置（{appInfos.length}）
            </button>
            {pathsOpen ? (
              <ul className="mx-paths-list">
                {appInfos.map((info) => (
                  <li key={info.app}>
                    <span className="mx-paths-name">{info.label}</span>
                    <span className="mx-paths-path mono">{info.path}</span>
                  </li>
                ))}
              </ul>
            ) : null}
          </div>
        ) : null}
      </SectionCard>

      <McpServerDialog
        open={editor.open}
        initial={editor.initial}
        appInfos={appInfos}
        existingIds={servers.map((server) => server.id)}
        existingNames={servers.map((server) => server.name)}
        onClose={() => setEditor({ open: false, initial: null })}
        onSaved={() => void handleSaved()}
      />
    </div>
  );
}
