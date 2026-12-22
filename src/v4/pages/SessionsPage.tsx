import { useShallow } from "zustand/react/shallow";
import { useEffect, useMemo, useState } from "react";
import { toast } from "sonner";

import * as api from "@/lib/api";
import type { Session } from "@/lib/types";
import { buildResumeCommand, normalizeResumeClient, sessionResumeClientOf, type ResumeClient } from "@/lib/session-resume";
import { Icon, PageHead, PlatformFilterBar, PlatformChip, SegTabs } from "../ui";
import { AgentSessionsTab } from "../features/agent-sessions/AgentSessionsTab";
import {
  buildSessionMarkdown,
  buildSessionsMarkdown,
  downloadMarkdownFile,
  markdownFileName,
  type SessionMarkdownInput,
} from "../features/agent-sessions/markdown";
import { PLATFORM_FILTERS, PLATFORM_SCOPES, useV4Store, type V4PlatformKey } from "../store";
import { useV4AccountsShared as useV4Accounts } from "../useAccountsData";

interface Row {
  id: string;
  scope: string;
  title: string;
  client: string;
  project: string;
  account: string;
  updated: string;
  active: boolean;
  hasHistory?: boolean;
  isCopy?: boolean;
  /** 仅原型演示数据携带；真实会话索引无缓存 / 轮次字段，不伪造。 */
  cache?: number;
  turns?: number;
  resumeClient: ResumeClient | null;
  command: string | null;
}

const DEMO_ROWS: Row[] = [
  { id: "a7f3c2d1-9b4e-4c6a-8f21-0d5e6b7c8a91", scope: "wb-cn", title: "重构 Tauri 命令面", client: "Claude Code", project: "workbuddy-switch", account: "jackey@example.com", cache: 82, turns: 14, updated: "11:18", active: false, hasHistory: true, resumeClient: "claude-code", command: "claude --resume a7f3c2d1-9b4e-4c6a-8f21-0d5e6b7c8a91" },
  { id: "b2e4d6f8-1a3c-4e5f-9b7d-2c4a6e8f0b13", scope: "wb-global", title: "修复 SPA 深链 MIME", client: "Claude Code", project: "workbuddy-switch", account: "jackey-global@example.com", cache: 76, turns: 6, updated: "10:52", active: false, hasHistory: true, resumeClient: "claude-code", command: "claude --resume b2e4d6f8-1a3c-4e5f-9b7d-2c4a6e8f0b13" },
  { id: "c9d1e3f5-7a2b-4c6d-8e0f-1a3b5c7d9e21", scope: "wb-cn", title: "网关 Key 生命周期", client: "Codex", project: "workbuddy-switch", account: "qa-bot@example.com", cache: 34, turns: 9, updated: "10:20", active: false, hasHistory: true, resumeClient: "codex", command: "codex resume c9d1e3f5-7a2b-4c6d-8e0f-1a3b5c7d9e21" },
  { id: "demo-t4", scope: "trae-cn", title: "账号池选号策略", client: "未标注客户端", project: "other-tools", account: "trae-main@example.com", cache: 18, turns: 4, updated: "昨天 22:41", active: false, hasHistory: true, resumeClient: null, command: null },
  { id: "demo-q5", scope: "qoder-cn", title: "文档结构整理", client: "未标注客户端", project: "other-tools", account: "qoder-main@example.com", cache: 61, turns: 11, updated: "昨天 18:03", active: false, hasHistory: true, resumeClient: null, command: null },
];

function clientLabel(resumeClient: ResumeClient | null, rawClient: unknown): string {
  if (resumeClient === "claude-code") return "Claude Code";
  if (resumeClient === "codex") return "Codex";
  if (typeof rawClient === "string" && rawClient.trim()) return rawClient.trim();
  return "未标注客户端";
}

function regionOfScope(scope: string): "cn" | "global" {
  return scope.endsWith("global") ? "global" : "cn";
}

export function SessionsPage() {
  const store = useV4Store(useShallow((s) => ({
    sessionFilter: s.sessionFilter, sessionPlatform: s.sessionPlatform, sessionSource: s.sessionSource, sessionQuery: s.sessionQuery,
    sessionView: s.sessionView, set: s.set, anno: s.anno,
  })));
  const { accounts } = useV4Accounts();
  const demo = api.isDemoMode();
  const [rows, setRows] = useState<Row[]>(() => (demo ? DEMO_ROWS : []));
  const [currentByScope, setCurrentByScope] = useState<Record<string, string>>({});
  const [loadErrors, setLoadErrors] = useState<string[]>([]);
  const [loading, setLoading] = useState(!demo);
  const [resumeMenuId, setResumeMenuId] = useState<string | null>(null);
  const [impactMenuId, setImpactMenuId] = useState<string | null>(null);
  const [exportedIds, setExportedIds] = useState<Set<string>>(new Set());
  const [exporting, setExporting] = useState(false);
  // Agent 会话 tab 的列表计数由 AgentSessionsTab 上报，用于 tab 徽标（原型 v12SessionTabs）。
  const [agentSessionCount, setAgentSessionCount] = useState<number | null>(null);

  useEffect(() => {
    if (demo) return;
    let cancelled = false;
    setLoading(true);
    setLoadErrors([]);
    void Promise.allSettled([api.listSessions("cn"), api.listSessions("global")]).then(([cnRes, globalRes]) => {
      if (cancelled) return;
      const errors: string[] = [];
      const scopes: [string, Awaited<ReturnType<typeof api.listSessions>> | null, string][] = [
        ["wb-cn", cnRes.status === "fulfilled" ? cnRes.value : null, "国内版"],
        ["wb-global", globalRes.status === "fulfilled" ? globalRes.value : null, "国际版"],
      ];
      if (cnRes.status === "rejected") errors.push(`国内版会话读取失败：${api.asError(cnRes.reason)}`);
      if (globalRes.status === "rejected") errors.push(`国际版会话读取失败：${api.asError(globalRes.reason)}`);
      const nextRows: Row[] = [];
      const nextCurrent: Record<string, string> = {};
      for (const [scope, response, label] of scopes) {
        if (!response) continue;
        if (response.current) nextCurrent[scope] = response.current;
        for (const raw of response.sessions ?? []) {
          const rawRecord = raw as Session & Record<string, unknown>;
          const rawClient = sessionResumeClientOf(rawRecord);
          const resumeClient = normalizeResumeClient(rawClient);
          nextRows.push({
            id: raw.id,
            scope,
            title: raw.title || "未命名会话",
            client: clientLabel(resumeClient, rawClient),
            project: raw.cwd ? raw.cwd.split(/[\\/]/).filter(Boolean).pop() || raw.cwd : "—",
            account: response.current ?? `${label}当前账号`,
            updated: raw.updatedAt ? new Date(raw.updatedAt).toLocaleString("zh-CN", { month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit" }) : "—",
            active: false,
            hasHistory: raw.hasHistory,
            isCopy: raw.isCopy,
            resumeClient,
            command: resumeClient ? buildResumeCommand(raw.id, resumeClient) : null,
          });
        }
      }
      setRows(nextRows);
      setCurrentByScope(nextCurrent);
      setLoadErrors(errors);
      setLoading(false);
    });
    return () => { cancelled = true; };
  }, [demo]);

  function accountLabel(scope: string): string {
    const matched = accounts.find((a) => a.platform === "workbuddy" && a.scope === scope && a.current);
    return matched?.name ?? currentByScope[scope] ?? "未返回当前账号";
  }

  const platformFilter: V4PlatformKey = PLATFORM_FILTERS[store.sessionPlatform] ? store.sessionPlatform : "all";
  const platformSessions = useMemo(
    () => rows.filter((s) => PLATFORM_SCOPES[platformFilter].includes(s.scope)),
    [rows, platformFilter],
  );
  const hasCacheMetric = demo && platformSessions.some((s) => s.cache !== undefined);
  const shown = platformSessions.filter((s) => {
    const q = store.sessionQuery.trim().toLowerCase();
    if (hasCacheMetric) {
      if (store.sessionFilter === "warm" && (s.cache ?? 0) < 60) return false;
      if (store.sessionFilter === "cold" && (s.cache ?? 0) >= 60) return false;
    }
    if (q && !`${s.title} ${s.client} ${accountLabel(s.scope)} ${s.project} ${s.id}`.toLowerCase().includes(q)) return false;
    return true;
  });
  const warm = platformSessions.filter((s) => (s.cache ?? 0) >= 60).length;
  const historyCount = platformSessions.filter((s) => s.hasHistory).length;
  const s0 = shown[0] || platformSessions[0] || rows[0];
  const counts: Partial<Record<V4PlatformKey, number>> = { all: rows.length };
  for (const key of Object.keys(PLATFORM_FILTERS) as V4PlatformKey[]) {
    if (key !== "all") counts[key] = rows.filter((s) => PLATFORM_SCOPES[key].includes(s.scope)).length;
  }

  function copyText(text: string, msg: string) {
    try { void navigator.clipboard?.writeText(text).catch(() => {}); } catch { /* ignore */ }
    toast(msg);
  }

  function resumePop(row: Row) {
    if (resumeMenuId !== row.id || !row.command) return null;
    return (
      <div className="resume-pop" role="menu" data-role="resume-pop" data-session-resume={row.id}>
        <div className="resume-pop-head"><Icon name="terminal" size={12} /><b>续跑 ▾ · 终端续跑命令</b><span>· 会话已显式标注客户端 {row.client} · 仅复制命令，不自动执行</span></div>
        <span className="resume-cmd" data-role="resume-cmd">{row.command}</span>
        <button type="button" className="btn sm primary" data-act={`copy-resume|${row.id}`} onClick={() => copyText(row.command as string, `已复制终端续跑命令：${row.command}`)}><Icon name="copy" size={12} /> 复制终端续跑命令</button>
        <button type="button" className="btn sm ghost" data-act={`resume-menu|${row.id}`} onClick={() => setResumeMenuId(null)}>收起</button>
      </div>
    );
  }

  function resumeBtn(row: Row) {
    if (!row.command) return null;
    return (
      <button
        type="button"
        className="btn sm ghost resume-btn"
        data-write=""
        data-act={`resume-menu|${row.id}`}
        aria-haspopup="menu"
        aria-expanded={resumeMenuId === row.id}
        onClick={() => setResumeMenuId((cur) => (cur === row.id ? null : row.id))}
      >
        <Icon name="terminal" size={13} /> 续跑 ▾
      </button>
    );
  }

  /** 卡片视图「⋯」菜单：原型 v8SessionFoot 里的「换号影响」入口（data-act 沿用 open-impact）。 */
  function impactBtn(row: Row) {
    return (
      <button
        type="button"
        className="btn sm ghost"
        data-act={`impact-menu|${row.id}`}
        aria-haspopup="menu"
        aria-expanded={impactMenuId === row.id}
        aria-label="更多操作"
        title="更多操作"
        onClick={() => setImpactMenuId((cur) => (cur === row.id ? null : row.id))}
      >
        ⋯
      </button>
    );
  }

  function impactPop(row: Row) {
    if (impactMenuId !== row.id) return null;
    return (
      <div
        className="resume-pop"
        role="menu"
        data-role="impact-pop"
        data-session-impact={row.id}
        style={{ borderColor: "color-mix(in oklch, var(--warning) 32%, var(--border))", background: "color-mix(in oklch, var(--warning) 7%, var(--card))" }}
      >
        <div className="resume-pop-head"><Icon name="alert" size={12} /><b>换号影响</b><span>· 换号可能影响会话关联与缓存命中，外部影响以实际客户端为准</span></div>
        <button type="button" className="btn sm" data-act={`open-impact|${row.id}`} onClick={() => { setImpactMenuId(null); impactRow(row); }}>查看换号影响说明</button>
        <button type="button" className="btn sm ghost" data-act={`impact-menu|${row.id}`} onClick={() => setImpactMenuId(null)}>收起</button>
      </div>
    );
  }

  async function exportRows(targets: Row[]) {
    if (exporting || targets.length === 0) return;
    setExporting(true);
    try {
      let save: (options?: unknown) => Promise<string | null>;
      try {
        ({ save } = (await import("@tauri-apps/plugin-dialog")) as unknown as {
          save: (options?: unknown) => Promise<string | null>;
        });
      } catch {
        toast.error("会话导出仅桌面端可用（当前环境无法打开另存为对话框）");
        return;
      }
      const byScope = new Map<string, Row[]>();
      for (const row of targets) {
        const bucket = byScope.get(row.scope) ?? [];
        bucket.push(row);
        byScope.set(row.scope, bucket);
      }
      const saved: string[] = [];
      for (const [scope, scopeRows] of byScope) {
        const stamp = new Date().toISOString().replace(/[:.]/g, "-").slice(0, 19);
        const picked = await save({
          defaultPath: `BuddySwitch-sessions-${scope}-${stamp}.json`,
          filters: [{ name: "会话包 JSON", extensions: ["json"] }],
        });
        if (typeof picked !== "string" || picked.trim() === "") continue;
        const report = await api.exportSessionsBundle(picked, {
          region: regionOfScope(scope),
          sessionIds: scopeRows.map((r) => r.id),
        });
        saved.push(...scopeRows.map((r) => r.id));
        const skipped = report.skipped.length;
        toast.success(
          skipped > 0 ? `已导出 ${report.exported} 个会话（跳过 ${skipped} 个）` : `已导出 ${report.exported} 个会话`,
          { description: report.path },
        );
      }
      if (saved.length > 0) {
        setExportedIds((prev) => new Set([...prev, ...saved]));
      }
    } catch (error) {
      toast.error(`导出失败：${api.asError(error)}`);
    } finally {
      setExporting(false);
    }
  }

  const exportRow = (row: Row) => void exportRows([row]);
  const exportAll = () => void exportRows(shown);
  const impactRow = (row: Row) => store.set({ drawer: { type: "impact", payload: `${row.id}|${row.scope}|${row.title}` } });

  // 前端生成 Markdown（S6）：平台会话索引只有元数据，模型 / 工具摘要在「Agent 会话」tab 的消息里。
  function rowToMarkdownInput(row: Row): SessionMarkdownInput {
    return {
      title: row.title,
      sessionId: row.id,
      scope: row.scope,
      client: row.client,
      project: row.project === "—" ? undefined : row.project,
      account: accountLabel(row.scope),
      updatedAt: row.updated && row.updated !== "—" ? row.updated : undefined,
    };
  }

  function exportMdRow(row: Row) {
    try {
      const markdown = buildSessionMarkdown(rowToMarkdownInput(row));
      const filename = markdownFileName(row.title, row.id);
      downloadMarkdownFile(filename, markdown);
      toast.success(`已导出 Markdown：${filename}（只写本地）`);
    } catch (error) {
      toast.error(`Markdown 导出失败：${error instanceof Error ? error.message : String(error)}`);
    }
  }

  function exportMdAll() {
    if (shown.length === 0) return;
    try {
      const markdown = buildSessionsMarkdown(shown.map(rowToMarkdownInput));
      const stamp = new Date().toISOString().replace(/[:.]/g, "-").slice(0, 19);
      const filename = `BuddySwitch-sessions-markdown-${stamp}.md`;
      downloadMarkdownFile(filename, markdown);
      toast.success(`已导出 ${shown.length} 个会话的 Markdown（只写本地）`);
    } catch (error) {
      toast.error(`Markdown 导出失败：${error instanceof Error ? error.message : String(error)}`);
    }
  }

  const body = !shown.length ? (
    <div className="card">
      <div className="empty">
        <h3>{loading ? "正在加载会话…" : "没有匹配的会话"}</h3>
        <p>{loading ? "正在读取当前账号的会话索引。" : (store.sessionQuery || platformFilter !== "all" ? "试试清空搜索或切换平台筛选。" : "当前账号没有可用会话记录。")}</p>
        {!loading && (store.sessionQuery || store.sessionFilter !== "all" || platformFilter !== "all") ? (
          <button type="button" className="btn" data-act="session-clear" onClick={() => store.set({ sessionQuery: "", sessionFilter: "all", sessionPlatform: "all" })}>清空筛选</button>
        ) : null}
      </div>
    </div>
  ) : store.sessionView === "tree" ? (() => {
    const byProj: Record<string, Row[]> = {};
    shown.forEach((s) => { (byProj[s.project] = byProj[s.project] || []).push(s); });
    return Object.keys(byProj).map((proj) => (
      <section className="card" data-session-group={proj} key={proj} style={{ marginBottom: 12 }}>
        <div className="card-head"><h3><Icon name="file" size={13} /> {proj}</h3><span className="card-sub">{byProj[proj].length} 个会话 · 按项目分组</span></div>
        {byProj[proj].map((s) => (
          <div className="tree-session" key={s.id}>
            <div className="list-row" data-session={s.id} data-scope={s.scope} data-resume-client={s.resumeClient || "unknown"}>
              <div className="lr-main">
                <div className="lr-title">{s.title} {s.active ? <span className="chip info">续跑中</span> : null}</div>
                <div className="lr-desc"><PlatformChip scope={s.scope} /> {s.client} · 绑定 {accountLabel(s.scope)} · {s.hasHistory ? "有历史" : "无历史"} · 更新于 {s.updated}</div>
              </div>
              {s.cache !== undefined ? <span className={`chip ${s.cache >= 60 ? "ok" : s.cache >= 30 ? "warn" : ""}`}>缓存 {s.cache}%</span> : null}
              <button type="button" className="btn sm" data-act={`open-impact|${s.id}`} onClick={() => impactRow(s)}>换号影响</button>
              {resumeBtn(s)}
              <button type="button" className="btn sm ghost" data-act={`export-session-md|${s.id}`} title="前端生成 Markdown（会话索引元数据；含模型 / 工具摘要的完整导出请在「Agent 会话」tab）" onClick={() => exportMdRow(s)}>MD</button>
              <button type="button" className="btn sm ghost" disabled={exporting} data-write="" data-act={`export-session|${s.id}`} title="导出 JSON 会话包（后端格式，保留旧钩子）" onClick={() => exportRow(s)}>{exportedIds.has(s.id) ? "已导出" : "导出 JSON"}</button>
            </div>
            {resumePop(s)}
          </div>
        ))}
      </section>
    ));
  })() : (
    <div className="stack">
      {shown.map((s) => (
        <div className="session-card" key={s.id} data-session={s.id} data-scope={s.scope} data-resume-client={s.resumeClient || "unknown"}>
          <div className="session-main">
            <div className="session-title">{s.title} {s.active ? <span className="chip info">续跑中</span> : null} {s.isCopy ? <span className="chip outline">复制产物</span> : null}</div>
            <div className="session-meta">
              <PlatformChip scope={s.scope} />
              <span className="chip">{s.client}</span>
              <span className="chip outline">{s.project}</span>
              <span className="chip outline">绑定 {accountLabel(s.scope)}</span>
              <span className={`chip ${s.hasHistory ? "ok" : "outline"}`}>{s.hasHistory ? "有历史" : "无历史"}</span>
              {s.cache !== undefined ? <span className={`chip ${s.cache >= 60 ? "ok" : s.cache >= 30 ? "warn" : ""}`}>缓存命中 {s.cache}% · {s.cache >= 60 ? "暖" : s.cache >= 30 ? "一般" : "冷"}</span> : null}
              <span className="tiny">{s.turns !== undefined ? `${s.turns} 轮 · ` : ""}更新于 {s.updated}</span>
            </div>
          </div>
          <div className="plugin-foot">
            {resumeBtn(s)}
            <button type="button" className="btn sm ghost" data-act={`export-session-md|${s.id}`} title="前端生成 Markdown（会话索引元数据；含模型 / 工具摘要的完整导出请在「Agent 会话」tab）" onClick={() => exportMdRow(s)}>MD</button>
            <button type="button" className="btn sm ghost" disabled={exporting} data-write="" data-act={`export-session|${s.id}`} title="导出 JSON 会话包（后端格式，保留旧钩子）" onClick={() => exportRow(s)}>{exportedIds.has(s.id) ? "已导出" : "导出 JSON"}</button>
            {impactBtn(s)}
            {store.anno ? <span className="anno">X2 · WS-26 终端续跑</span> : null}
          </div>
          {resumePop(s)}
          {impactPop(s)}
        </div>
      ))}
    </div>
  );

  return (
    <div data-role="sessions-page">
      <PageHead
        eyebrow="工作台 · 全部平台聚合"
        anno={store.anno ? "X2 · WP-G · 第二波 M" : undefined}
        title="会话"
        subtitle="查看各客户端会话的连续性，并在需要时续跑。"
        actions={(
          <>
            <span className={`chip ${exportedIds.size > 0 ? "ok" : "outline"}`}>已导出 {exportedIds.size} / {rows.length}</span>
            <button type="button" className="btn" disabled={shown.length === 0} data-act="export-all-md" title="前端生成 Markdown（当前筛选的会话索引元数据，Blob 下载，只写本地）" onClick={exportMdAll}>
              <Icon name="file" size={14} /> 导出 Markdown（当前筛选）
            </button>
            <button type="button" className="btn" disabled={exporting || shown.length === 0} data-write="" data-act="export-all" title="导出 JSON 会话包（后端格式，保留旧钩子）" onClick={exportAll}>
              <Icon name="file" size={14} /> {exporting ? "导出中…" : "导出当前筛选（JSON）"}
            </button>
          </>
        )}
      />
      <div style={{ display: "flex", alignItems: "center", gap: 12, flexWrap: "wrap" }}>
        <SegTabs
          actPrefix="session-source"
          dataRole="session-source-tabs"
          active={store.sessionSource}
          onSelect={(id) => store.set({ sessionSource: id === "agents" ? "agents" : "platform" })}
          tabs={[
            { id: "platform", label: "平台会话", badge: rows.length },
            { id: "agents", label: "Agent 会话", badge: agentSessionCount ?? undefined },
          ]}
        />
        <span className="tiny" data-role="session-source-note" style={{ marginBottom: 12 }}>
          平台会话来自平台账号池；Agent 会话扫描本机各 Agent CLI / IDE 的会话记录（只读）。
        </span>
      </div>
      {store.sessionSource === "agents" ? <AgentSessionsTab onCountChange={setAgentSessionCount} /> : (
        <>
      <PlatformFilterBar dest="session" active={platformFilter} onSelect={(k) => store.set({ sessionPlatform: k })} counts={counts} />

      {loadErrors.length > 0 ? <div className="notice" style={{ marginBottom: 10 }}>{loadErrors.join("；")}</div> : null}

      <div className="toolbar">
        <div className="seg">
          <button type="button" className={store.sessionView === "list" ? "on" : ""} data-act="session-view|list" onClick={() => store.set({ sessionView: "list" })}>卡片</button>
          <button type="button" className={store.sessionView === "tree" ? "on" : ""} data-act="session-view|tree" onClick={() => store.set({ sessionView: "tree" })}>项目树</button>
        </div>
        {hasCacheMetric ? (
          <div className="seg">
            <button type="button" className={store.sessionFilter === "all" ? "on" : ""} data-act="session-filter|all" onClick={() => store.set({ sessionFilter: "all" })}>全部 {platformSessions.length}</button>
            <button type="button" className={store.sessionFilter === "warm" ? "on" : ""} data-act="session-filter|warm" onClick={() => store.set({ sessionFilter: "warm" })}>缓存暖 {warm}</button>
            <button type="button" className={store.sessionFilter === "cold" ? "on" : ""} data-act="session-filter|cold" onClick={() => store.set({ sessionFilter: "cold" })}>缓存冷 {platformSessions.length - warm}</button>
          </div>
        ) : (
          <span className="chip outline">共 {platformSessions.length} 个会话 · 有历史 {historyCount} 个</span>
        )}
        <label className="search-input">
          <Icon name="search" size={14} />
          <input id="session-search" type="text" placeholder="搜索会话 / 客户端 / 平台 / 账号…" value={store.sessionQuery} onChange={(e) => store.set({ sessionQuery: e.target.value })} />
        </label>
        {(store.sessionQuery || store.sessionFilter !== "all" || platformFilter !== "all") ? (
          <button type="button" className="btn sm ghost" data-act="session-clear" onClick={() => store.set({ sessionQuery: "", sessionFilter: "all", sessionPlatform: "all" })}>清空筛选</button>
        ) : null}
        <span className="tiny">显示 {shown.length} / {platformSessions.length}</span>
      </div>

      {s0 ? (
        <section className="card">
          <div className="card-head">
            <h3>连续性提示</h3>
            <span className="card-sub"><PlatformChip scope={s0.scope} /> 绑定 {accountLabel(s0.scope)} · {s0.hasHistory ? "有历史记录" : "无历史记录"}</span>
            <span className="grow" />
            <span className={`chip ${s0.command ? "ok" : "outline"}`}>{s0.command ? "可复制续跑命令" : "不提供续跑入口"}</span>
          </div>
          <div className="grid cols-2">
            <div>
              <div className="kv"><span className="k">绑定账号</span><span className="v">{accountLabel(s0.scope)}</span></div>
              <div className="kv"><span className="k">会话客户端</span><span className="v">{s0.client}</span></div>
              <div className="kv"><span className="k">最近更新</span><span className="v">{s0.updated}</span></div>
              <div className="kv"><span className="k">导出格式</span><span className="v">会话包 JSON / Markdown（前端生成，只写本地）</span></div>
            </div>
            <div>
              <div className="notice">会话索引不包含缓存命中与轮次字段，因此这里不展示这两项推断值。换号可能影响会话关联与缓存命中，外部影响需以实际客户端为准。</div>
              <div className="resume-rule" data-role="resume-rule">
                <Icon name="terminal" size={13} />
                <span><b>终端续跑（X2 · WS-26）：</b>仅当会话索引明确给出客户端字段 <span className="code-inline">claude-code</span> / <span className="code-inline">codex</span> 时显示入口，生成对应恢复命令；当前索引未提供客户端字段时<b>不猜测、不渲染入口</b>（fail-closed）。</span>
              </div>
            </div>
          </div>
        </section>
      ) : null}

      <div style={{ marginTop: 12 }}>
        {loading ? <div className="card"><div className="empty"><p>正在加载会话…</p></div></div> : body}
      </div>
        </>
      )}
    </div>
  );
}