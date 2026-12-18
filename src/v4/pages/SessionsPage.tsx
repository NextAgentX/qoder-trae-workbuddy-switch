import { useShallow } from "zustand/react/shallow";
import { useEffect, useMemo, useState } from "react";
import { toast } from "sonner";

import * as api from "@/lib/api";
import type { Session } from "@/lib/types";
import { Icon, PageHead, PlatformFilterBar, PlatformChip } from "../ui";
import { PLATFORM_FILTERS, PLATFORM_SCOPES, useV4Store, type V4PlatformKey } from "../store";

interface Row {
  id: string;
  scope: string;
  title: string;
  client: string;
  project: string;
  account: string;
  updated: string;
  cache: number;
  turns: number;
  active: boolean;
  isCopy?: boolean;
  resumeClient: string | null;
  resumeId: string;
}

const DEMO_SESSIONS: Row[] = [
  { id: "s1", scope: "wb-cn", title: "重构 Tauri 命令面", client: "Claude Code", project: "workbuddy-switch", account: "jackey@example.com", cache: 82, turns: 14, updated: "11:18", active: false, resumeClient: "claude-code", resumeId: "a7f3c2d1-9b4e-4c6a-8f21-0d5e6b7c8a91" },
  { id: "s2", scope: "wb-global", title: "修复 SPA 深链 MIME", client: "Claude Code", project: "workbuddy-switch", account: "jackey-global@example.com", cache: 76, turns: 6, updated: "10:52", active: false, resumeClient: "claude-code", resumeId: "b2e4d6f8-1a3c-4e5f-9b7d-2c4a6e8f0b13" },
  { id: "s3", scope: "wb-cn", title: "网关 Key 生命周期", client: "Codex", project: "workbuddy-switch", account: "qa-bot@example.com", cache: 34, turns: 9, updated: "10:20", active: false, resumeClient: "codex", resumeId: "c9d1e3f5-7a2b-4c6d-8e0f-1a3b5c7d9e21" },
  { id: "s4", scope: "trae-cn", title: "账号池选号策略", client: "OpenCode", project: "other-tools", account: "trae-main@example.com", cache: 18, turns: 4, updated: "昨天 22:41", active: false, resumeClient: null, resumeId: "" },
  { id: "s5", scope: "qoder-cn", title: "文档结构整理", client: "DSH", project: "other-tools", account: "qoder-main@example.com", cache: 61, turns: 11, updated: "昨天 18:03", active: false, resumeClient: null, resumeId: "" },
];

function resumeCommand(row: Row): string | null {
  if (!row.resumeId) return null;
  if (row.resumeClient === "claude-code") return `claude --resume ${row.resumeId}`;
  if (row.resumeClient === "codex") return `codex resume ${row.resumeId}`;
  return null;
}

export function SessionsPage() {
  const store = useV4Store(useShallow((s) => ({
    sessionFilter: s.sessionFilter, sessionPlatform: s.sessionPlatform, sessionQuery: s.sessionQuery,
    sessionView: s.sessionView, set: s.set, anno: s.anno,
  })));
  const [rows, setRows] = useState<Row[]>(() => (api.isDemoMode() ? DEMO_SESSIONS : []));
  const [loading, setLoading] = useState(!api.isDemoMode());
  const [resumeMenuId, setResumeMenuId] = useState<string | null>(null);
  const [exportedAll, setExportedAll] = useState(false);

  useEffect(() => {
    if (api.isDemoMode()) return;
    let cancelled = false;
    setLoading(true);
    void Promise.all([
      api.listSessions("cn").catch(() => ({ sessions: [] as Session[] })),
      api.listSessions("global").catch(() => ({ sessions: [] as Session[] })),
    ]).then(([cn, global]) => {
      if (cancelled) return;
      const toRow = (s: Session, scope: string): Row => ({
        id: s.id,
        scope,
        title: s.title || "未命名会话",
        client: "Claude Code",
        project: s.cwd ? s.cwd.split(/[\\/]/).filter(Boolean).pop() || s.cwd : "—",
        account: scope === "wb-cn" ? "国内版账号" : "国际版账号",
        updated: s.updatedAt ? new Date(s.updatedAt).toLocaleString("zh-CN", { month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit" }) : "—",
        cache: 0,
        turns: 0,
        active: false,
        isCopy: s.isCopy,
        resumeClient: s.id ? "claude-code" : null,
        resumeId: s.id || "",
      });
      setRows([...cn.sessions.map((s) => toRow(s, "wb-cn")), ...global.sessions.map((s) => toRow(s, "wb-global"))]);
      setLoading(false);
    });
    return () => { cancelled = true; };
  }, []);

  const platformFilter: V4PlatformKey = PLATFORM_FILTERS[store.sessionPlatform] ? store.sessionPlatform : "all";
  const platformSessions = useMemo(
    () => rows.filter((s) => PLATFORM_SCOPES[platformFilter].includes(s.scope)),
    [rows, platformFilter],
  );
  const shown = platformSessions.filter((s) => {
    const q = store.sessionQuery.trim().toLowerCase();
    if (store.sessionFilter === "warm" && s.cache < 60) return false;
    if (store.sessionFilter === "cold" && s.cache >= 60) return false;
    if (q && !`${s.title} ${s.client} ${s.account} ${s.project}`.toLowerCase().includes(q)) return false;
    return true;
  });
  const warm = platformSessions.filter((s) => s.cache >= 60).length;
  const s0 = shown[0] || platformSessions[0] || rows[0];
  const counts: Partial<Record<V4PlatformKey, number>> = { all: rows.length };
  for (const key of Object.keys(PLATFORM_FILTERS) as V4PlatformKey[]) {
    if (key !== "all") counts[key] = rows.filter((s) => PLATFORM_SCOPES[key].includes(s.scope)).length;
  }

  function copyText(text: string, msg: string) {
    try { void navigator.clipboard?.writeText(text).catch(() => {}); } catch { /* ignore */ }
    toast(msg);
  }

  function resumeBtn(row: Row) {
    const cmd = resumeCommand(row);
    if (!cmd) return null;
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
        <Icon name="terminal" size={13} /> 终端续跑
      </button>
    );
  }

  function resumePop(row: Row) {
    if (resumeMenuId !== row.id) return null;
    const cmd = resumeCommand(row);
    if (!cmd) return null;
    return (
      <div className="resume-pop" role="menu" data-role="resume-pop" data-session-resume={row.id}>
        <div className="resume-pop-head"><Icon name="terminal" size={12} /><b>终端续跑</b><span>· 已判定客户端 {row.client} · 会话 id 直接续跑</span></div>
        <span className="resume-cmd" data-role="resume-cmd">{cmd}</span>
        <button type="button" className="btn sm primary" data-act={`copy-resume|${row.id}`} onClick={() => copyText(cmd, `已复制终端续跑命令：${cmd}`)}><Icon name="copy" size={12} /> 复制命令</button>
        <button type="button" className="btn sm" data-write="" data-act={`resume-session|${row.id}`} onClick={() => toast(`已在终端继续：${row.title}`)}>在终端继续</button>
        <button type="button" className="btn sm ghost" data-act={`resume-menu|${row.id}`} onClick={() => setResumeMenuId(null)}>收起</button>
      </div>
    );
  }

  const exportRow = (row: Row) => {
    setExportedAll(false);
    toast(`已导出 Markdown：${row.title}.md（仅写本地）`);
  };
  const resumeRow = (row: Row) => toast(`已在 ${row.scope} 内继续会话：${row.title}`);
  const impactRow = (row: Row) => store.set({ drawer: { type: "impact", payload: row.id } });

  const body = !shown.length ? (
    <div className="card">
      <div className="empty">
        <h3>没有匹配的会话</h3>
        <p>试试清空搜索或切换平台 / 缓存筛选。</p>
        <button type="button" className="btn" data-act="session-clear" onClick={() => store.set({ sessionQuery: "", sessionFilter: "all", sessionPlatform: "all" })}>清空筛选</button>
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
                <div className="lr-desc"><PlatformChip scope={s.scope} /> {s.client} · 绑定 {s.account} · {s.turns} 轮 · 更新于 {s.updated}</div>
              </div>
              <span className={`chip ${s.cache >= 60 ? "ok" : s.cache >= 30 ? "warn" : ""}`}>缓存 {s.cache}%</span>
              <button type="button" className="btn sm" data-act={`open-impact|${s.id}`} onClick={() => impactRow(s)}>影响</button>
              <button type="button" className="btn sm" data-write="" data-act={`resume-session|${s.id}`} onClick={() => resumeRow(s)}>续跑</button>
              {resumeBtn(s)}
              <button type="button" className="btn sm ghost" data-write="" data-act={`export-session|${s.id}`} onClick={() => exportRow(s)}>导出</button>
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
              <span className="chip outline">绑定 {s.account}</span>
              <span className={`chip ${s.cache >= 60 ? "ok" : s.cache >= 30 ? "warn" : ""}`}>缓存命中 {s.cache}% · {s.cache >= 60 ? "暖" : s.cache >= 30 ? "一般" : "冷"}</span>
              <span className="tiny">{s.turns} 轮 · 更新于 {s.updated}</span>
            </div>
          </div>
          <div className="plugin-foot">
            <button type="button" className="btn sm" data-act={`open-impact|${s.id}`} onClick={() => impactRow(s)}>换号影响</button>
            <button type="button" className="btn sm" data-write="" data-act={`resume-session|${s.id}`} onClick={() => resumeRow(s)}>{s.active ? "继续中…" : "续跑"}</button>
            {resumeBtn(s)}
            <button type="button" className="btn sm ghost" data-write="" data-act={`export-session|${s.id}`} onClick={() => exportRow(s)}>导出 Markdown</button>
            {store.anno ? <span className="anno">X2 · WS-26 终端续跑</span> : null}
          </div>
          {resumePop(s)}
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
        subtitle="聚合所有平台的会话；页内按平台与客户端筛选，每条会话标明所属平台 / 区域。在现有会话工作台之上补「连续性」：绑定账号、缓存暖度、换号 / 续跑前先看影响；支持列表 / 项目树与 Markdown 导出。"
        actions={(
          <>
            <span className={`chip ${exportedAll ? "ok" : "outline"}`}>已导出 {exportedAll ? rows.length : 0} / {rows.length}</span>
            <button type="button" className="btn" data-write="" data-act="export-all" onClick={() => { setExportedAll(true); toast(`已导出全部 ${rows.length} 个会话为 Markdown（仅写本地）`); }}>
              <Icon name="file" size={14} /> {exportedAll ? "重新导出全部 Markdown" : "导出全部 Markdown"}
            </button>
          </>
        )}
      />
      <PlatformFilterBar dest="session" active={platformFilter} onSelect={(k) => store.set({ sessionPlatform: k })} counts={counts} />

      <div className="toolbar">
        <div className="seg">
          <button type="button" className={store.sessionView === "list" ? "on" : ""} data-act="session-view|list" onClick={() => store.set({ sessionView: "list" })}>列表</button>
          <button type="button" className={store.sessionView === "tree" ? "on" : ""} data-act="session-view|tree" onClick={() => store.set({ sessionView: "tree" })}>项目树</button>
        </div>
        <div className="seg">
          <button type="button" className={store.sessionFilter === "all" ? "on" : ""} data-act="session-filter|all" onClick={() => store.set({ sessionFilter: "all" })}>全部 {platformSessions.length}</button>
          <button type="button" className={store.sessionFilter === "warm" ? "on" : ""} data-act="session-filter|warm" onClick={() => store.set({ sessionFilter: "warm" })}>缓存暖 {warm}</button>
          <button type="button" className={store.sessionFilter === "cold" ? "on" : ""} data-act="session-filter|cold" onClick={() => store.set({ sessionFilter: "cold" })}>缓存冷 {platformSessions.length - warm}</button>
        </div>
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
            <span className="card-sub"><PlatformChip scope={s0.scope} /> 绑定 {s0.account} · 缓存命中 {s0.cache}%</span>
            <span className="grow" />
            <span className="chip ok">续跑可用</span>
          </div>
          <div className="grid cols-2">
            <div>
              <div className="kv"><span className="k">绑定账号（session binding）</span><span className="v">{s0.account}</span></div>
              <div className="kv"><span className="k">缓存暖度</span><span className="v">{s0.cache}% <span className={`chip ${s0.cache >= 60 ? "ok" : "warn"}`}>{s0.cache >= 60 ? "cache-worth" : "cache-miss 风险"}</span></span></div>
              <div className="kv"><span className="k">最近一次换号</span><span className="v">{s0.turns > 10 ? `无 · 保持同一账号 ${s0.turns} 轮` : "无"}</span></div>
              <div className="kv"><span className="k">导出格式</span><span className="v">Markdown（含模型 / 时间 / 工具摘要）· 只写本地</span></div>
            </div>
            <div>
              <div className="notice">换号会影响 prompt cache 与首字节延迟。<button type="button" className="btn sm" style={{ marginLeft: 6 }} data-act="open-impact" onClick={() => impactRow(s0)}>换到 qa-bot 会怎样？</button></div>
              <div className="resume-rule" data-role="resume-rule">
                <Icon name="terminal" size={13} />
                <span><b>终端续跑（X2 · WS-26）：</b>仅当会话索引明确判定客户端为 <span className="code-inline">claude-code</span> 或 <span className="code-inline">codex</span> 时显示入口，生成 <span className="code-inline">claude --resume &lt;id&gt;</span> / <span className="code-inline">codex resume &lt;id&gt;</span>；未知客户端（如 OpenCode / DSH）不猜测、不渲染入口（<b>fail-closed</b>）。</span>
              </div>
            </div>
          </div>
        </section>
      ) : null}

      <div style={{ marginTop: 12 }}>
        {loading ? <div className="card"><div className="empty"><p>正在加载会话…</p></div></div> : body}
      </div>
    </div>
  );
}
