// 工作流 B · 会话管理主页面（对照 cc-switch components/sessions/SessionManagerPage.tsx）。
// 能力：按 provider 扫描合并、应用筛选（含计数）、元数据多词搜索、正文全文搜索（竞态取消）、
// 时间/项目分组、Codex/Grok 归档筛选、选择模式 + 批量删除、单条删除、删除确认对话框、
// 来源路径对话框、虚拟列表、阅读器（见 SessionReader）、终端续跑/复制/导出。
// 删除由 API 层按路径核对回执；同键冲突在发送前拆分，结果未知时刷新而不重复删除。

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import "./manager.css";
import { Icon } from "../../../ui";
import {
  deleteAgentSessionsBatch,
  getAgentSessionSettings,
  getCachedAgentSessionsList,
  invalidateAgentSessionsListCache,
  listAgentSessions,
  resumeAgentSessionInTerminal,
  revealAgentSessionPath,
  saveAgentSessionSettings,
  type AgentSessionContentHit,
  type AgentSessionMeta,
} from "@/lib/api/agent-sessions";
import {
  APP_DISPLAY_NAME,
  SESSION_APP_IDS,
  appDisplayName,
  formatSessionTitle,
  getSessionKey,
  groupSessionsByProject,
  groupSessionsByTime,
  isArchivedSession,
  sortSessionsByTime,
} from "./session-manager-utils";
import { useSessionSearch } from "./useSessionSearch";
import { useSessionContentSearch } from "./useSessionContentSearch";
import { useSessionIndex, indexStateLabel } from "./useSessionIndex";
import { SessionItem, SessionSnippetRow } from "./SessionItem";
import { CcSessionReader as SessionReader, type ReaderInitialFind } from "../cc-reader/CcSessionReader";
import {
  SessionDeleteDialog,
  SessionIndexDialog,
  SessionSourcesDialog,
  SessionTerminalSettingsDialog,
  type ArchiveSelectionInfo,
} from "./SessionDialogs";
import { AppGlyph } from "./AppGlyph";

type GroupMode = "time" | "project";
type ArchiveFilter = "all" | "active" | "archived";

interface ToastState {
  id: number;
  text: string;
  kind: "ok" | "err";
}

/* ---------------- 虚拟列表（数据描述符与行元素拆分；固定行高免逐行测量） ---------------- */

type RowDescriptor =
  | {
      kind: "group";
      variant: "time" | "project";
      key: string;
      /** 估算高度（首次渲染 / jsdom 无布局时使用）；分组头动态高度由 ResizeObserver 测量覆盖。 */
      estimate: number;
      sticky: true;
      label: string;
      groupKey: string;
      collapsed: boolean;
      sessionCount: number;
    }
  | { kind: "session"; key: string; estimate: number; session: AgentSessionMeta; showDir: boolean }
  | { kind: "snippet"; key: string; estimate: number; text: string; messageIndex: number | null; session: AgentSessionMeta };

interface VirtualRowsHandlers {
  selectionMode: boolean;
  isChecked: (key: string) => boolean;
  searchQuery: string;
  showAppIcon: boolean;
  contentHitFor: (session: AgentSessionMeta) => AgentSessionContentHit | undefined;
  onOpen: (session: AgentSessionMeta) => void;
  onOpenAtMessage: (session: AgentSessionMeta, messageIndex: number) => void;
  onToggleChecked: (key: string, checked: boolean) => void;
  onStartSelect: (session: AgentSessionMeta) => void;
  onLaunch: (session: AgentSessionMeta) => void;
  onCopyResume: (session: AgentSessionMeta) => void;
  onCopyId: (session: AgentSessionMeta) => void;
  onCopySource: (session: AgentSessionMeta) => void;
  onRevealSource: (session: AgentSessionMeta) => void;
  onDelete: (session: AgentSessionMeta) => void;
  onToggleGroup: (groupKey: string) => void;
}

/** 分组头：动态高度行，挂载 / 内容变化时由 ResizeObserver 上报真实 offsetHeight。 */
function MeasuredGroupRow({
  rowKey,
  top,
  reportHeight,
  children,
}: {
  rowKey: string;
  top: number;
  reportHeight: (key: string, height: number) => void;
  children: ReactNode;
}) {
  const ref = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const measure = () => {
      const h = el.offsetHeight;
      if (h > 0) reportHeight(rowKey, h);
    };
    measure();
    if (typeof ResizeObserver !== "undefined") {
      const observer = new ResizeObserver(measure);
      observer.observe(el);
      return () => observer.disconnect();
    }
    return undefined;
  }, [rowKey, reportHeight]);
  return (
    <div ref={ref} style={{ position: "absolute", top, left: 0, right: 0 }}>
      {children}
    </div>
  );
}

function VirtualRows({ rows, resetKey, handlers }: { rows: RowDescriptor[]; resetKey: string; handlers: VirtualRowsHandlers }) {
  const scrollRef = useRef<HTMLDivElement>(null);
  const [scrollTop, setScrollTop] = useState(0);
  const [viewport, setViewport] = useState(640);
  const groupHeightsRef = useRef<Map<string, number>>(new Map());
  const [measureVersion, setMeasureVersion] = useState(0);
  const rafRef = useRef<number | null>(null);
  const pendingTopRef = useRef(0);

  const reportHeight = useCallback((key: string, height: number) => {
    if (height <= 0) return;
    if (groupHeightsRef.current.get(key) !== height) {
      groupHeightsRef.current.set(key, height);
      setMeasureVersion((v) => v + 1);
    }
  }, []);

  const rowHeight = useCallback(
    (row: RowDescriptor): number => {
      if (row.kind === "group") return groupHeightsRef.current.get(row.key) ?? row.estimate;
      return row.estimate;
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [measureVersion],
  );

  const prefix = useMemo(() => {
    const sums = [0];
    for (const row of rows) sums.push(sums[sums.length - 1] + rowHeight(row));
    return sums;
  }, [rows, rowHeight]);
  const total = prefix[prefix.length - 1] ?? 0;

  useEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    const update = () => setViewport(el.clientHeight);
    update();
    const observer = new ResizeObserver(update);
    observer.observe(el);

    // scroll 事件经 rAF 节流后再写 state；监听器 passive，不阻塞浏览器滚动。
    const onScroll = () => {
      pendingTopRef.current = el.scrollTop;
      if (rafRef.current != null) return;
      rafRef.current = requestAnimationFrame(() => {
        rafRef.current = null;
        setScrollTop(pendingTopRef.current);
      });
    };
    el.addEventListener("scroll", onScroll, { passive: true });
    return () => {
      observer.disconnect();
      el.removeEventListener("scroll", onScroll);
      if (rafRef.current != null) cancelAnimationFrame(rafRef.current);
    };
  }, []);

  useEffect(() => {
    const el = scrollRef.current;
    if (el && typeof el.scrollTo === "function") el.scrollTo({ top: 0 });
    setScrollTop(0);
  }, [resetKey]);

  const overscan = 10;
  // 收起分组 / 过滤后总高变小，浏览器钳制滚动位置可能晚于本次渲染一拍；
  // 先按当前总高钳制参与窗口计算，避免瞬时算出空窗口（整块闪空）。
  const viewScrollTop = Math.min(scrollTop, Math.max(0, total - viewport));
  let lo = 0;
  let hi = rows.length;
  const target = viewScrollTop - overscan;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (prefix[mid + 1] < target) lo = mid + 1;
    else hi = mid;
  }
  const start = lo;
  let end = start;
  while (end < rows.length && prefix[end] < viewScrollTop + viewport + overscan) end++;
  const visible = rows.slice(start, end);

  // 当前吸顶分组头：最后一个顶部已越过视口上沿的 sticky 行。
  let activeStickyIndex = -1;
  for (let i = 0; i < rows.length; i++) {
    if (rows[i].kind === "group" && prefix[i] <= viewScrollTop + 1) activeStickyIndex = i;
    else if (prefix[i] > viewScrollTop + 1) break;
  }
  const activeSticky = activeStickyIndex >= 0 ? rows[activeStickyIndex] : null;
  // 吸顶头在流内占据自身高度（h），而它顶替的激活分组行虽不渲染、高度仍在 prefix 里。
  // 若直接按 prefix 定位，整列内容会被吸顶头再向下推 h，导致分组头与首行之间出现 h 高空白。
  // 把流内行统一上移 h、容器总高也减去 h：每行的全局位置仍恰好等于 prefix，吸顶头成为纯覆盖层。
  const stickyOffset = activeSticky ? rowHeight(activeSticky) : 0;

  const renderGroup = (row: Extract<RowDescriptor, { kind: "group" }>) => {
    if (row.variant === "time") {
      return <div className="sm-group-head sm-time-head">{row.label}</div>;
    }
    return (
      <button
        type="button"
        className="sm-group-head sm-project-head"
        onClick={() => handlers.onToggleGroup(row.groupKey)}
      >
        <Icon name={row.collapsed ? "chevronRight" : "chevronDown"} size={13} />
        <span className="sm-project-label" title={row.label}>
          {row.label}
        </span>
        <span className="sm-group-count">{row.sessionCount}</span>
      </button>
    );
  };

  return (
    <div ref={scrollRef} className="sm-list-scroll">
      {activeSticky && activeSticky.kind === "group" ? (
        <div className="sm-sticky-head" aria-hidden="false">
          {renderGroup(activeSticky)}
        </div>
      ) : null}
      <div style={{ position: "relative", height: Math.max(0, total - stickyOffset) }}>
        {visible.map((row, i) => {
          const index = start + i;
          const rowTop = prefix[index] - stickyOffset;
          // 激活的吸顶头由浮层渲染，流内不再重复占位。
          if (row.kind === "group" && index === activeStickyIndex) return null;

          if (row.kind === "group") {
            return (
              <MeasuredGroupRow key={row.key} rowKey={row.key} top={rowTop} reportHeight={reportHeight}>
                {renderGroup(row)}
              </MeasuredGroupRow>
            );
          }

          if (row.kind === "snippet") {
            return (
              <div
                key={row.key}
                style={{ position: "absolute", top: rowTop, left: 0, right: 0, height: row.estimate }}
              >
                <SessionSnippetRow
                  text={row.text}
                  query={handlers.searchQuery}
                  messageIndex={row.messageIndex ?? -1}
                  showAppIcon={handlers.showAppIcon}
                  onOpenAt={(messageIndex) => handlers.onOpenAtMessage(row.session, messageIndex)}
                />
              </div>
            );
          }

          const session = row.session;
          const key = getSessionKey(session);
          return (
            <div
              key={row.key}
              style={{ position: "absolute", top: rowTop, left: 0, right: 0, height: row.estimate }}
            >
              <SessionItem
                session={session}
                showAppIcon={handlers.showAppIcon}
                showDir={row.showDir}
                selectionMode={handlers.selectionMode}
                isChecked={handlers.isChecked(key)}
                searchQuery={handlers.searchQuery}
                contentHit={handlers.contentHitFor(session)}
                launchTerminal="终端"
                bordered
                openButtonId={`sm-open-${key.replace(/[^a-zA-Z0-9]/g, "_")}`}
                onOpen={handlers.onOpen}
                onOpenAtMessage={handlers.onOpenAtMessage}
                onToggleChecked={handlers.onToggleChecked}
                onStartSelect={handlers.onStartSelect}
                onLaunch={handlers.onLaunch}
                onCopyResume={handlers.onCopyResume}
                onCopyId={handlers.onCopyId}
                onCopySource={handlers.onCopySource}
                onRevealSource={handlers.onRevealSource}
                onDelete={handlers.onDelete}
              />
            </div>
          );
        })}
      </div>
    </div>
  );
}

/* ---------------- 主页面 ---------------- */

export function SessionManagerPage({
  onCountChange,
  onReaderChange,
}: {
  onCountChange?: (count: number) => void;
  /** 阅读页开关变化（外层据此隐藏页头，让阅读器占满内容区） */
  onReaderChange?: (open: boolean) => void;
}) {
  // SWR：模块级缓存命中时先用上次结果立即渲染（不闪 loading），后台静默刷新。
  const [sessions, setSessions] = useState<AgentSessionMeta[]>(() => getCachedAgentSessionsList()?.sessions ?? []);
  const [loading, setLoading] = useState(() => getCachedAgentSessionsList()?.sessions == null);
  const [error, setError] = useState<string | null>(null);
  const [warning, setWarning] = useState<string | null>(() => getCachedAgentSessionsList()?.warning ?? null);

  const [query, setQuery] = useState("");
  const [appFilter, setAppFilter] = useState<string>("all");
  const [archiveFilter, setArchiveFilter] = useState<ArchiveFilter>("all");
  const [groupMode, setGroupMode] = useState<GroupMode>("time");
  const [collapsedProjects, setCollapsedProjects] = useState<Set<string>>(new Set());

  const [contentEnabled, setContentEnabled] = useState(false);
  const contentSearch = useSessionContentSearch({
    enabled: contentEnabled,
    query,
    providerFilter: appFilter,
  });

  const [selectionMode, setSelectionMode] = useState(false);
  const [selectedKeys, setSelectedKeys] = useState<Set<string>>(new Set());

  const [deleteTargets, setDeleteTargets] = useState<AgentSessionMeta[] | null>(null);
  const [deleteSource, setDeleteSource] = useState<"row" | "reader" | "bar">("row");
  const [deleting, setDeleting] = useState(false);
  const [deleteError, setDeleteError] = useState<string | null>(null);

  const [whereOpen, setWhereOpen] = useState(false);
  const [appMenuOpen, setAppMenuOpen] = useState(false);
  const [moreMenuOpen, setMoreMenuOpen] = useState(false);

  const [readerKey, setReaderKey] = useState<string | null>(null);
  const [readerFind, setReaderFind] = useState<ReaderInitialFind | null>(null);

  // B2：正文索引同步 / 状态 / 清除（对话框入口在工具栏与「更多」菜单）。
  const sessionIndex = useSessionIndex();
  const [indexOpen, setIndexOpen] = useState(false);

  // B3：首选终端设置（桌面端持久化到 agent_sessions_settings.json）。
  const [terminalOpen, setTerminalOpen] = useState(false);
  const [preferredTerminal, setPreferredTerminal] = useState("");
  const [terminalSaving, setTerminalSaving] = useState(false);
  const [terminalError, setTerminalError] = useState<string | null>(null);

  const [toast, setToast] = useState<ToastState | null>(null);
  const toastTimer = useRef<number | null>(null);

  const showToast = useCallback((text: string, kind: "ok" | "err" = "ok") => {
    if (toastTimer.current) window.clearTimeout(toastTimer.current);
    setToast({ id: Date.now(), text, kind });
    toastTimer.current = window.setTimeout(() => setToast(null), 2800);
  }, []);

  /* ---------- 数据加载 ---------- */

  const listVersion = useRef(0);
  const loadList = useCallback(async () => {
    const version = ++listVersion.current;
    setError(null);
    // SWR 缓存命中时不切回全量 loading，避免切 tab 重新挂载闪骨架屏。
    const hadCache = getCachedAgentSessionsList() != null;
    if (!hadCache) setLoading(true);
    try {
      const result = await listAgentSessions();
      if (version !== listVersion.current) return;
      setSessions(result.sessions ?? []);
      setReaderKey((key) => key && result.sessions?.some((s) => getSessionKey(s) === key) ? key : null);
      setWarning(result.warning ?? null);
      onCountChange?.(result.sessions?.length ?? 0);
    } catch (err) {
      if (version === listVersion.current) setError(err instanceof Error ? err.message : "加载会话列表失败");
    } finally {
      if (version === listVersion.current) setLoading(false);
    }
  }, [onCountChange]);

  useEffect(() => {
    void loadList();
  }, [loadList]);

  /* ---------- 派生：应用计数 / 范围过滤 ---------- */

  const providerCounts = useMemo(() => {
    const map = new Map<string, number>();
    for (const session of sessions) map.set(session.providerId, (map.get(session.providerId) ?? 0) + 1);
    return map;
  }, [sessions]);

  const menuApps = useMemo(
    () =>
      [...SESSION_APP_IDS].sort(
        (a, b) => (providerCounts.get(b) ?? 0) - (providerCounts.get(a) ?? 0) || SESSION_APP_IDS.indexOf(a) - SESSION_APP_IDS.indexOf(b),
      ),
    [providerCounts],
  );

  const appScoped = useMemo(
    () => (appFilter === "all" ? sessions : sessions.filter((s) => s.providerId === appFilter)),
    [sessions, appFilter],
  );

  const archiveScoped = useMemo(() => {
    if (archiveFilter === "all") return appScoped;
    return appScoped.filter((s) => (archiveFilter === "archived" ? isArchivedSession(s) : !isArchivedSession(s)));
  }, [appScoped, archiveFilter]);

  const { debouncedQuery, filteredSessions } = useSessionSearch({
    sessions: archiveScoped,
    query,
    providerFilter: appFilter,
    providerIds: SESSION_APP_IDS,
  });

  /* 正文命中合并：元数据结果 + 正文独有命中（去重），并按归档范围收口。 */
  const displaySessions = useMemo(() => {
    if (!contentEnabled || contentSearch.searchedQuery.trim().length < 2 || contentSearch.hits.size === 0) {
      return filteredSessions;
    }
    const metaKeys = new Set(filteredSessions.map(getSessionKey));
    const scopeKeys = new Set(archiveScoped.map(getSessionKey));
    const extra: AgentSessionMeta[] = [];
    for (const [key] of contentSearch.hits) {
      if (metaKeys.has(key) || !scopeKeys.has(key)) continue;
      const session = sessions.find((s) => getSessionKey(s) === key);
      if (session) extra.push(session);
    }
    return sortSessionsByTime([...filteredSessions, ...extra]);
  }, [contentEnabled, contentSearch.searchedQuery, contentSearch.hits, filteredSessions, archiveScoped, sessions]);

  const contentHitFor = useCallback(
    (session: AgentSessionMeta) => contentSearch.hits.get(getSessionKey(session)),
    [contentSearch.hits],
  );

  const groups = useMemo(() => {
    if (groupMode === "project") return groupSessionsByProject(displaySessions);
    return groupSessionsByTime(displaySessions);
  }, [displaySessions, groupMode]);

  const orderedSessions = useMemo(() => sortSessionsByTime(displaySessions), [displaySessions]);

  const displayKeys = useMemo(() => new Set(displaySessions.map(getSessionKey)), [displaySessions]);

  /* ---------- 选择模式 ---------- */

  const selectedSessions = useMemo(
    () => sessions.filter((s) => selectedKeys.has(getSessionKey(s))),
    [sessions, selectedKeys],
  );
  const hiddenSelectedCount = useMemo(
    () => selectedSessions.filter((s) => !displayKeys.has(getSessionKey(s))).length,
    [selectedSessions, displayKeys],
  );

  useEffect(() => {
    // 切换应用 / 归档 / 搜索后清理不在当前范围的选择，避免批量删除误删不可见项。
    setSelectedKeys((prev) => {
      if (prev.size === 0) return prev;
      const next = new Set<string>();
      for (const key of prev) if (displayKeys.has(key)) next.add(key);
      return next;
    });
  }, [displayKeys]);

  const enterSelection = useCallback((session?: AgentSessionMeta) => {
    setSelectionMode(true);
    if (session) setSelectedKeys(new Set([getSessionKey(session)]));
  }, []);

  const toggleChecked = useCallback((key: string, checked: boolean) => {
    setSelectedKeys((prev) => {
      const next = new Set(prev);
      if (checked) next.add(key);
      else next.delete(key);
      return next;
    });
  }, []);

  const selectAllVisible = useCallback(() => {
    setSelectedKeys(new Set(displaySessions.map(getSessionKey)));
  }, [displaySessions]);

  const clearSelection = useCallback(() => setSelectedKeys(new Set()), []);
  const exitSelection = useCallback(() => {
    setSelectionMode(false);
    setSelectedKeys(new Set());
  }, []);

  /* ---------- 删除 ---------- */

  const requestDelete = useCallback((targets: AgentSessionMeta[], source: "row" | "reader" | "bar") => {
    if (targets.length === 0 || loading || error || deleting) return;
    setDeleteTargets(targets);
    setDeleteSource(source);
    setDeleteError(null);
  }, [loading, error, deleting]);

  const confirmDelete = useCallback(async () => {
    const targets = deleteTargets ?? [];
    if (targets.length === 0 || deleting) return;
    setDeleting(true);
    setDeleteError(null);
    const outcomes = await deleteAgentSessionsBatch({ sessions: targets }).catch(() => []);
    const uncertain = outcomes.length !== targets.length || outcomes.some((outcome) => outcome.unknown);
    const byKey = new Map(targets.map((session) => [getSessionKey(session), session]));
    const removedKeys = new Set<string>();
    const failures: string[] = [];
    for (const outcome of outcomes) {
      if (outcome.success) {
        removedKeys.add(outcome.key);
      } else {
        const session = byKey.get(outcome.key);
        failures.push(
          `${session ? formatSessionTitle(session) : outcome.key}：${outcome.error ?? "删除失败"}`,
        );
      }
    }
    if (removedKeys.size > 0) {
      setSessions((prev) => prev.filter((s) => !removedKeys.has(getSessionKey(s))));
      setSelectedKeys((prev) => {
        const next = new Set(prev);
        for (const key of removedKeys) next.delete(key);
        return next;
      });
      setReaderKey((key) => key && removedKeys.has(key) ? null : key);
      // 列表已变：作废模块级缓存，避免下次挂载展示已删除会话。
      ++listVersion.current;
      invalidateAgentSessionsListCache();
      showToast(`已删除 ${removedKeys.size} 个会话`);
    }
    setDeleteTargets(null);
    if (uncertain) {
      setDeleteError(failures.join("\n") || "删除结果未知，请核对刷新后的列表");
      invalidateAgentSessionsListCache();
      await loadList();
    } else if (failures.length > 0) {
      setDeleteError(failures.join("\n"));
    } else if (deleteSource === "bar") exitSelection();
    setDeleting(false);
  }, [deleteTargets, deleteSource, deleting, loadList, showToast, exitSelection]);

  /* ---------- 阅读器 ---------- */

  // B2：阅读器内部通过 useProgressiveMessages 渐进分页加载，页面只持有当前会话键与定位条件。
  const openReader = useCallback(
    (session: AgentSessionMeta, find?: ReaderInitialFind | null) => {
      setReaderKey(getSessionKey(session));
      setReaderFind(find ?? null);
    },
    [],
  );

  const closeReader = useCallback(() => {
    setReaderKey(null);
    setReaderFind(null);
  }, []);

  const readerSession = useMemo(
    () => sessions.find((s) => getSessionKey(s) === readerKey) ?? null,
    [sessions, readerKey],
  );
  useEffect(() => {
    onReaderChange?.(Boolean(readerSession));
  }, [readerSession, onReaderChange]);
  const readerIndex = useMemo(
    () => orderedSessions.findIndex((s) => getSessionKey(s) === readerKey),
    [orderedSessions, readerKey],
  );
  const hasPrev = readerIndex > 0;
  const hasNext = readerIndex >= 0 && readerIndex < orderedSessions.length - 1;

  const jumpReader = useCallback(
    (direction: -1 | 1) => {
      const nextIndex = readerIndex + direction;
      const target = orderedSessions[nextIndex];
      if (target) void openReader(target);
    },
    [readerIndex, orderedSessions, openReader],
  );

  /* ---------- 复制 / 终端 / 导出 ---------- */

  const copyText = useCallback(
    async (text: string, okMessage: string) => {
      if (!text) {
        showToast("没有可复制的内容", "err");
        return;
      }
      try {
        await navigator.clipboard.writeText(text);
        showToast(okMessage);
      } catch {
        showToast("复制失败，请手动选择复制", "err");
      }
    },
    [showToast],
  );

  const handleLaunch = useCallback(
    async (session: AgentSessionMeta) => {
      try {
        const result = await resumeAgentSessionInTerminal({
          providerId: session.providerId,
          sessionId: session.sessionId,
          preferredTerminal: preferredTerminal || undefined,
        });
        if (result.launched) {
          showToast(`已在${result.terminal ? ` ${result.terminal} ` : "终端"}中恢复${result.cwd ? `：${result.cwd}` : ""}`);
          return;
        }
        if (session.resumeCommand) {
          await copyText(session.resumeCommand, "终端续跑命令已复制（桌面端暂不可自动拉起）");
        } else {
          showToast("该会话暂不支持终端续跑", "err");
        }
      } catch {
        // web/演示环境或宿主拉起失败：降级为复制恢复命令（与旧详情面板口径一致）。
        if (session.resumeCommand) {
          await copyText(session.resumeCommand, "终端续跑命令已复制（当前环境无法自动拉起）");
        } else {
          showToast("当前环境无法在本机打开终端", "err");
        }
      }
    },
    [copyText, showToast, preferredTerminal],
  );

  /* ---------- B3 首选终端设置 ---------- */

  const openTerminalSettings = useCallback(() => {
    setTerminalError(null);
    setTerminalOpen(true);
    // 打开时拉取已保存值；命令未整合 / web 环境失败时静默回退「自动选择」。
    void getAgentSessionSettings()
      .then((settings) => setPreferredTerminal(typeof settings.preferredTerminal === "string" ? settings.preferredTerminal : ""))
      .catch(() => setPreferredTerminal(""));
  }, []);

  const saveTerminalSettings = useCallback(
    async (value: string) => {
      setTerminalSaving(true);
      setTerminalError(null);
      try {
        const result = await saveAgentSessionSettings({ preferredTerminal: value });
        if (result.saved === false) throw new Error("后端未确认保存");
        setPreferredTerminal(value);
        setTerminalOpen(false);
        showToast(value ? "首选终端已保存" : "已恢复为自动选择终端");
      } catch (err) {
        setTerminalError(err instanceof Error ? err.message : "保存首选终端失败");
      } finally {
        setTerminalSaving(false);
      }
    },
    [showToast],
  );

  const handleReveal = useCallback(
    async (session: AgentSessionMeta) => {
      if (!session.sourcePath) {
        showToast("该会话没有源文件路径", "err");
        return;
      }
      try {
        const result = await revealAgentSessionPath({ sourcePath: session.sourcePath });
        if (result.ok) {
          showToast("已在文件管理器中显示源文件");
          return;
        }
        showToast(result.error || "无法打开文件管理器", "err");
      } catch {
        // web/演示环境或宿主打开失败：降级为复制源文件路径。
        await copyText(session.sourcePath, "源文件路径已复制（当前环境无法打开文件管理器）");
      }
    },
    [copyText, showToast],
  );

  /* ---------- 稳定行回调（memo 比较依赖引用稳定，避免选中态变化全行重渲染） ---------- */

  const handleOpenSession = useCallback(
    (session: AgentSessionMeta) => { void openReader(session); },
    [openReader],
  );
  const handleOpenAtMessage = useCallback(
    (session: AgentSessionMeta, messageIndex: number) => {
      void openReader(session, { query: debouncedQuery, messageIndex });
    },
    [openReader, debouncedQuery],
  );
  const handleToggleCheckedRow = useCallback(
    (key: string, checked: boolean) => toggleChecked(key, checked),
    [toggleChecked],
  );
  const handleStartSelectRow = useCallback(
    (session: AgentSessionMeta) => enterSelection(session),
    [enterSelection],
  );
  const handleLaunchRow = useCallback(
    (session: AgentSessionMeta) => { void handleLaunch(session); },
    [handleLaunch],
  );
  const handleCopyResumeRow = useCallback(
    (session: AgentSessionMeta) => { void copyText(session.resumeCommand ?? "", "恢复命令已复制"); },
    [copyText],
  );
  const handleCopyIdRow = useCallback(
    (session: AgentSessionMeta) => { void copyText(session.sessionId, "会话 ID 已复制"); },
    [copyText],
  );
  const handleCopySourceRow = useCallback(
    (session: AgentSessionMeta) => { void copyText(session.sourcePath ?? "", "源文件路径已复制"); },
    [copyText],
  );
  const handleRevealRow = useCallback(
    (session: AgentSessionMeta) => { void handleReveal(session); },
    [handleReveal],
  );
  const handleDeleteRow = useCallback(
    (session: AgentSessionMeta) => { requestDelete([session], "row"); },
    [requestDelete],
  );
  const handleToggleGroup = useCallback((groupKey: string) => {
    setCollapsedProjects((prev) => {
      const next = new Set(prev);
      if (next.has(groupKey)) next.delete(groupKey);
      else next.add(groupKey);
      return next;
    });
  }, []);

  /* 项目分组的「全部展开 / 全部收起」：只针对当前可见的项目分组计算禁用态。 */
  const projectGroupKeys = useMemo(
    () =>
      groupMode === "project"
        ? (groups as ReturnType<typeof groupSessionsByProject>).map((group) => group.key)
        : [],
    [groups, groupMode],
  );
  const collapsedProjectCount = useMemo(
    () => projectGroupKeys.reduce((count, key) => count + (collapsedProjects.has(key) ? 1 : 0), 0),
    [projectGroupKeys, collapsedProjects],
  );
  const expandAllProjects = useCallback(() => {
    setCollapsedProjects(new Set());
  }, []);
  const collapseAllProjects = useCallback(() => {
    setCollapsedProjects(new Set(projectGroupKeys));
  }, [projectGroupKeys]);

  /* ---------- 虚拟行描述符（只依赖数据 / 查询 / 分组；行元素只在可视窗口内构建） ---------- */

  const rows = useMemo<RowDescriptor[]>(() => {
    const out: RowDescriptor[] = [];
    const pushSession = (session: AgentSessionMeta, showDir: boolean, prefix: string) => {
      const key = getSessionKey(session);
      const rowKey = `${prefix}-${key}`;
      out.push({ kind: "session", key: rowKey, estimate: 56, session, showDir });
      if (!selectionMode) {
        const hit = contentHitFor(session);
        if (hit && hit.snippets.length > 1) {
          hit.snippets.slice(1).forEach((snippet, si) => {
            const messageIndex = typeof snippet.messageIndex === "number" ? snippet.messageIndex : null;
            out.push({
              kind: "snippet",
              key: `${rowKey}-snippet-${si}`,
              estimate: 20,
              text: snippet.text,
              messageIndex,
              session,
            });
          });
        }
      }
    };

    if (groupMode === "time") {
      for (const group of groups as ReturnType<typeof groupSessionsByTime>) {
        out.push({
          kind: "group",
          variant: "time",
          key: `time-${group.bucket}`,
          estimate: 28,
          sticky: true,
          label: group.label,
          groupKey: group.bucket,
          collapsed: false,
          sessionCount: group.sessions.length,
        });
        group.sessions.forEach((session) => pushSession(session, false, "time"));
      }
    } else {
      for (const group of groups as ReturnType<typeof groupSessionsByProject>) {
        const collapsed = collapsedProjects.has(group.key);
        out.push({
          kind: "group",
          variant: "project",
          key: `proj-${group.key}`,
          estimate: 36,
          sticky: true,
          label: group.label,
          groupKey: group.key,
          collapsed,
          sessionCount: group.sessions.length,
        });
        if (!collapsed) group.sessions.forEach((session) => pushSession(session, true, "proj"));
      }
    }
    return out;
  }, [groups, groupMode, collapsedProjects, selectionMode, contentHitFor]);

  const rowHandlers = useMemo<VirtualRowsHandlers>(
    () => ({
      selectionMode,
      isChecked: (key: string) => selectedKeys.has(key),
      searchQuery: debouncedQuery,
      showAppIcon: appFilter === "all",
      contentHitFor,
      onOpen: handleOpenSession,
      onOpenAtMessage: handleOpenAtMessage,
      onToggleChecked: handleToggleCheckedRow,
      onStartSelect: handleStartSelectRow,
      onLaunch: handleLaunchRow,
      onCopyResume: handleCopyResumeRow,
      onCopyId: handleCopyIdRow,
      onCopySource: handleCopySourceRow,
      onRevealSource: handleRevealRow,
      onDelete: handleDeleteRow,
      onToggleGroup: handleToggleGroup,
    }),
    [
      selectionMode,
      selectedKeys,
      debouncedQuery,
      appFilter,
      contentHitFor,
      handleOpenSession,
      handleOpenAtMessage,
      handleToggleCheckedRow,
      handleStartSelectRow,
      handleLaunchRow,
      handleCopyResumeRow,
      handleCopyIdRow,
      handleCopySourceRow,
      handleRevealRow,
      handleDeleteRow,
      handleToggleGroup,
    ],
  );

  const resetKey = `${appFilter}|${archiveFilter}|${groupMode}|${debouncedQuery}|${contentEnabled ? contentSearch.searchedQuery : ""}`;

  const archiveVisible = appFilter === "codex" || appFilter === "grokbuild";
  const currentAppLabel = appFilter === "all" ? "全部应用" : appDisplayName(appFilter);
  const countsKnown = !loading && !error;
  const searchPendingOrFailed = contentEnabled && (contentSearch.loading || contentSearch.indexBuilding || contentSearch.error);

  const archiveSelectionInfo: ArchiveSelectionInfo | undefined = selectionMode
    ? {
        status: archiveVisible ? `归档筛选：${archiveFilter === "all" ? "全部" : archiveFilter === "archived" ? "仅已归档" : "仅未归档"}` : "当前应用",
        query: debouncedQuery,
        hiddenCount: hiddenSelectedCount,
      }
    : undefined;

  return (
    <div className={readerSession ? "sm-page sm-page-reader" : "sm-page"}>
      {/* 阅读页打开时列表整块隐藏（对齐 cc-switch：阅读器占满内容区，返回后滚动位置还在） */}
      {!readerSession ? (
        <>
      {/* 工具栏（页面标题由外层 PageHead 提供；刷新 / 更多收进工具栏右端） */}
      <div className="sm-toolbar">
        <div className="sm-app-dropdown">
          <button type="button" className="sm-select-btn" onClick={() => setAppMenuOpen((v) => !v)}>
            {appFilter === "all" ? (
              <span className="sm-app-glyph" data-app="all" style={{ background: "var(--primary)" }}>
                <Icon name="layers" size={13} />
              </span>
            ) : (
              <AppGlyph app={appFilter} size={18} />
            )}
            <span>{currentAppLabel}</span>
            <span className="sm-select-count">{!countsKnown ? "—" : appFilter === "all" ? sessions.length : providerCounts.get(appFilter) ?? 0}</span>
            <Icon name="chevronDown" size={13} />
          </button>
          {appMenuOpen ? (
            <div className="sm-app-menu" role="listbox">
              <button
                type="button"
                role="option"
                aria-selected={appFilter === "all"}
                className={appFilter === "all" ? "sm-app-option sm-option-active" : "sm-app-option"}
                onClick={() => { setAppFilter("all"); setAppMenuOpen(false); }}
              >
                <span className="sm-app-glyph sm-app-glyph-all" data-app="all" aria-hidden="true">
                  <Icon name="layers" size={11} />
                </span>
                全部应用
                <span className="sm-option-count">{countsKnown ? sessions.length : "—"}</span>
              </button>
              {menuApps.map((app) => (
                <button
                  key={app}
                  type="button"
                  role="option"
                  aria-selected={appFilter === app}
                  className={appFilter === app ? "sm-app-option sm-option-active" : "sm-app-option"}
                  onClick={() => { setAppFilter(app); setAppMenuOpen(false); }}
                >
                  <AppGlyph app={app} size={16} />
                  {APP_DISPLAY_NAME[app]}
                  <span className="sm-option-count">{countsKnown ? providerCounts.get(app) ?? 0 : "—"}</span>
                </button>
              ))}
            </div>
          ) : null}
        </div>

        <div className="sm-search-box">
          <Icon name="search" size={14} className="sm-search-icon" />
          <input
            className="sm-search-input"
            value={query}
            placeholder={contentEnabled ? "搜索标题 / 项目 / ID，或消息正文…" : "搜索标题 / 项目 / 会话 ID…"}
            onChange={(event) => setQuery(event.target.value)}
            aria-label="搜索会话"
          />
          {query ? (
            <button type="button" className="sm-search-clear" aria-label="清空搜索" onClick={() => setQuery("")}>
              <Icon name="x" size={13} />
            </button>
          ) : null}
        </div>

        {archiveVisible ? (
          <select
            className="sm-select-native"
            value={archiveFilter}
            aria-label="归档筛选"
            onChange={(event) => setArchiveFilter(event.target.value as ArchiveFilter)}
          >
            <option value="all">全部归档状态</option>
            <option value="active">仅未归档</option>
            <option value="archived">仅已归档</option>
          </select>
        ) : null}

        <div className="sm-seg" role="tablist" aria-label="分组方式">
          <button
            type="button"
            role="tab"
            aria-selected={groupMode === "time"}
            className={groupMode === "time" ? "sm-seg-btn sm-seg-on" : "sm-seg-btn"}
            onClick={() => setGroupMode("time")}
          >
            按时间
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={groupMode === "project"}
            className={groupMode === "project" ? "sm-seg-btn sm-seg-on" : "sm-seg-btn"}
            onClick={() => setGroupMode("project")}
          >
            按项目
          </button>
        </div>

        {groupMode === "project" && projectGroupKeys.length > 0 ? (
          <div className="sm-group-bulk" role="group" aria-label="项目分组展开与收起">
            <button
              type="button"
              className="sm-group-bulk-btn"
              onClick={expandAllProjects}
              disabled={collapsedProjectCount === 0}
              title="展开全部项目分组"
            >
              <Icon name="chevronDown" size={12} /> 全部展开
            </button>
            <button
              type="button"
              className="sm-group-bulk-btn"
              onClick={collapseAllProjects}
              disabled={collapsedProjectCount === projectGroupKeys.length}
              title="收起全部项目分组"
            >
              <Icon name="chevronRight" size={12} /> 全部收起
            </button>
          </div>
        ) : null}

        <button
          type="button"
          className="btn sm-btn sm-index-btn"
          onClick={() => setIndexOpen(true)}
          title="正文搜索索引状态、同步与清除"
        >
          <Icon name="layers" size={13} />
          <span className="sm-index-dot" data-state={sessionIndex.status?.state ?? "unknown"} />
          <span className="sm-index-btn-label">{indexStateLabel(sessionIndex.status)}</span>
        </button>

        {countsKnown && !searchPendingOrFailed && <span className="sm-result-count">{displaySessions.length} 条</span>}

        <div className="sm-toolbar-actions">
          <button type="button" className="btn sm-btn" onClick={() => void loadList()} disabled={loading}>
            <Icon name="refresh" size={14} className={loading ? "sm-spin" : ""} /> 刷新
          </button>
          <div className="sm-menu-wrap">
            <button type="button" className="btn sm-btn" onClick={() => setMoreMenuOpen((v) => !v)}>
              <Icon name="more" size={14} /> 更多
            </button>
            {moreMenuOpen ? (
              <div className="sm-menu sm-menu-right" role="menu">
                <button
                  type="button"
                  role="menuitem"
                  onClick={() => { setMoreMenuOpen(false); enterSelection(); }}
                >
                  <Icon name="check" size={13} /> 选择多个会话
                </button>
                <button
                  type="button"
                  role="menuitem"
                  onClick={() => { setMoreMenuOpen(false); setContentEnabled((v) => !v); }}
                >
                  <Icon name="search" size={13} /> {contentEnabled ? "关闭正文搜索" : "开启正文搜索"}
                </button>
                <button
                  type="button"
                  role="menuitem"
                  onClick={() => { setMoreMenuOpen(false); setIndexOpen(true); }}
                >
                  <Icon name="layers" size={13} /> 正文搜索索引
                </button>
                <button
                  type="button"
                  role="menuitem"
                  onClick={() => { setMoreMenuOpen(false); openTerminalSettings(); }}
                >
                  <Icon name="settings2" size={13} /> 首选终端设置
                </button>
                <button type="button" role="menuitem" onClick={() => { setMoreMenuOpen(false); setWhereOpen(true); }}>
                  <Icon name="file" size={13} /> 会话记录在哪里
                </button>
              </div>
            ) : null}
          </div>
        </div>
      </div>

      {warning ? (
        <div className="sm-inline-hint">
          <Icon name="alert" size={13} /> {warning}
        </div>
      ) : null}

      {contentEnabled && contentSearch.loading ? (
        <div className="sm-inline-hint">
          <Icon name="refresh" size={13} className="sm-spin" />
          正文搜索中（实时扫描本机会话）…
          <button type="button" className="sm-link-btn" onClick={contentSearch.cancel}>停止</button>
        </div>
      ) : null}
      {contentEnabled && contentSearch.indexBuilding && !contentSearch.loading ? (
        <div className="sm-inline-hint">
          <Icon name="layers" size={13} /> {contentSearch.indexNotice} 索引完成后自动展示搜索结果
        </div>
      ) : null}
      {contentEnabled && contentSearch.error ? (
        <div className="sm-inline-error">
          <Icon name="alert" size={13} /> 正文搜索失败：{contentSearch.error}
          <button type="button" className="sm-link-btn" onClick={contentSearch.retry}>重试</button>
        </div>
      ) : null}
      {contentEnabled && contentSearch.searchedQuery && !searchPendingOrFailed ? (
        <div className="sm-inline-hint">
          正文搜索「{contentSearch.searchedQuery}」命中 {contentSearch.hits.size} 个会话
          {contentSearch.truncated ? "（结果已截断）" : ""}
          {contentSearch.scannedFiles > 0 ? ` · 扫描 ${contentSearch.scannedFiles} 个文件` : ""}
        </div>
      ) : null}

      {/* 选择模式批量条 */}
      {selectionMode ? (
        <div className="sm-batch-bar">
          <span className="sm-batch-count">已选 {selectedKeys.size} 个</span>
          <button type="button" className="sm-link-btn" onClick={selectAllVisible}>全选当前结果</button>
          <button type="button" className="sm-link-btn" onClick={clearSelection}>清除选择</button>
          <span className="sm-grow" />
          <button type="button" className="btn sm-btn" onClick={exitSelection}>退出选择</button>
          <button
            type="button"
            className="btn danger sm-btn"
            disabled={selectedKeys.size === 0}
            onClick={() => requestDelete(selectedSessions, "bar")}
          >
            <Icon name="trash" size={13} /> 删除所选{selectedKeys.size > 0 ? `（${selectedKeys.size}）` : ""}
          </button>
        </div>
      ) : null}

      {/* 列表 */}
      {loading ? (
        <div className="sm-list-state">
          <Icon name="refresh" size={20} className="sm-spin" />
          <span>正在扫描本机 Agent 会话…</span>
        </div>
      ) : error ? (
        <div className="sm-list-state sm-list-error">
          <Icon name="alert" size={20} />
          <span>{error}</span>
          <button type="button" className="btn" onClick={() => void loadList()}>重试</button>
        </div>
      ) : displaySessions.length === 0 ? (
        <div className="sm-list-state">
          <Icon name="search" size={22} />
          <span>
            {query.trim() || appFilter !== "all" || archiveFilter !== "all"
              ? "没有符合筛选条件的会话，试试更换关键词或应用。"
              : "尚未发现 Agent 会话。在对应 CLI 中产生对话后，点击刷新重新扫描。"}
          </span>
          {query.trim() || appFilter !== "all" || archiveFilter !== "all" ? (
            <button
              type="button"
              className="btn"
              onClick={() => { setQuery(""); setAppFilter("all"); setArchiveFilter("all"); }}
            >
              清除筛选
            </button>
          ) : null}
        </div>
      ) : (
        <VirtualRows rows={rows} resetKey={resetKey} handlers={rowHandlers} />
      )}
        </>
      ) : null}

      {/* 阅读器 */}
      {readerSession ? (
        <SessionReader
          key={readerKey}
          session={readerSession}
          initialFind={readerFind}
          hasPrev={hasPrev}
          hasNext={hasNext}
          launchTerminal="终端"
          onBack={closeReader}
          onPrev={() => jumpReader(-1)}
          onNext={() => jumpReader(1)}
          onDelete={() => requestDelete([readerSession], "reader")}
          onLaunch={() => void handleLaunch(readerSession)}
          onCopyText={(text, ok) => void copyText(text, ok)}
          onOpenTerminalSettings={openTerminalSettings}
        />
      ) : null}

      {/* 对话框 */}
      <SessionDeleteDialog
        targets={deleteTargets}
        archiveSelection={deleteSource === "bar" ? archiveSelectionInfo : undefined}
        pending={deleting}
        onConfirm={() => void confirmDelete()}
        onCancel={() => { if (!deleting) { setDeleteTargets(null); setDeleteError(null); } }}
      />
      {deleteError ? <div role="alert" className="sm-delete-error">{deleteError}</div> : null}
      <SessionSourcesDialog open={whereOpen} onClose={() => setWhereOpen(false)} />
      <SessionIndexDialog
        open={indexOpen}
        onClose={() => setIndexOpen(false)}
        status={sessionIndex.status}
        syncing={sessionIndex.syncing}
        clearing={sessionIndex.clearing}
        error={sessionIndex.error}
        onSync={() => void sessionIndex.sync(appFilter === "all" ? undefined : [appFilter])}
        onClear={() => void sessionIndex.clear()}
      />
      <SessionTerminalSettingsDialog
        open={terminalOpen}
        onClose={() => setTerminalOpen(false)}
        value={preferredTerminal}
        saving={terminalSaving}
        error={terminalError}
        onSave={(value) => void saveTerminalSettings(value)}
      />

      {/* Toast */}
      {toast ? (
        <div key={toast.id} className={`sm-toast sm-toast-${toast.kind}`} role="status">
          <Icon name={toast.kind === "ok" ? "checkCircle" : "alert"} size={14} />
          {toast.text}
        </div>
      ) : null}
    </div>
  );
}
