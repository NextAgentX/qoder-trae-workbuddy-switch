// §B 会话页「Agent 会话」tab：本机 Claude Code / Codex 会话列表 + 消息阅读区。
//
// 数据全部走 @/lib/api/agent-sessions 封装（不写死假数据）；列表过滤 / 分组 / 时间格式化 /
// blocks 归一化等纯逻辑拆在 ./filter、./format、./blocks，便于 vitest 单测。
// 本文件只负责状态编排、竞态取消与渲染；所有 hook 均在任何条件 return 之前调用。
//
// 重构（行为保持的纯文件拆分）：左列表拆到 ./SessionListPane，右阅读区拆到
// ./SessionDetailPane，消息块渲染拆到 ./SessionMessageBlocks；本文件保留状态、
// 取数、回调编排与两栏布局。

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { toast } from "sonner";
import { deleteAgentSession, getAgentSessionMessages, listAgentSessions, resumeAgentSessionInTerminal, searchAgentSessionsContent } from "@/lib/api/agent-sessions";
import { isDesktop } from "@/lib/api/client/env";
import type {
  AgentProjectGroup,
  AgentSessionContentHit,
  AgentSessionContentSearchPayload,
  AgentSessionMeta,
  AgentSessionProviderInfo,
} from "@/lib/api/agent-sessions";
import { ALL_PROVIDERS, buildProviderCounts, filterSessions, groupSessionsByProvider } from "./filter";
import { resumeCommandFor, providerLabel } from "./format";
import { normalizeMessages, type NormalizedMessage } from "./blocks";
import { buildContentSearchRequest, findSessionForHit } from "./content-search";
import { buildSessionMarkdown, downloadMarkdownFile, markdownFileName } from "./markdown";
import { SessionListPane, sessionKey } from "./SessionListPane";
import { SessionDetailPane } from "./SessionDetailPane";
import "./agent-sessions.css";

export interface AgentSessionsTabProps {
  /** 列表加载完成后上报会话总数，供外层「Agent 会话」tab 徽标使用（原型 v12SessionTabs）。 */
  onCountChange?: (count: number) => void;
}

/** 列表视图：按 Provider 分组（既有）或按项目跨账本分组（平台会话 × Agent 会话）。 */
type ListViewMode = "byProvider" | "byProject";

export function AgentSessionsTab({ onCountChange }: AgentSessionsTabProps = {}) {
  const [sessions, setSessions] = useState<AgentSessionMeta[]>([]);
  const [providers, setProviders] = useState<AgentSessionProviderInfo[]>([]);
  const [projectGroups, setProjectGroups] = useState<AgentProjectGroup[]>([]);
  const [listLoading, setListLoading] = useState(true);
  const [listError, setListError] = useState<string | null>(null);
  const [ledgerWarning, setLedgerWarning] = useState<string | null>(null);

  const [query, setQuery] = useState("");
  const [providerFilter, setProviderFilter] = useState<string>(ALL_PROVIDERS);
  const [viewMode, setViewMode] = useState<ListViewMode>("byProvider");

  const [selected, setSelected] = useState<AgentSessionMeta | null>(null);
  const [messages, setMessages] = useState<NormalizedMessage[]>([]);
  const [messagesLoading, setMessagesLoading] = useState(false);
  const [messagesError, setMessagesError] = useState<string | null>(null);
  const [msgReloadKey, setMsgReloadKey] = useState(0);

  // v20 W3：删除确认改为 V4Drawer 抽屉；confirmDelete 表示抽屉打开，deleting 为删除在途单飞锁，
  // deleteError 为抽屉内持久错误（失败可重试，不自动消失）。
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [deleteError, setDeleteError] = useState<string | null>(null);
  const [copying, setCopying] = useState(false);
  const [resumeTerminalLoading, setResumeTerminalLoading] = useState(false);
  const [resumeTerminalError, setResumeTerminalError] = useState<string | null>(null);

  // D3.1 跨会话正文搜索（只读）：状态与请求竞态；结果按会话聚合，点击跳转选中。
  const [contentActive, setContentActive] = useState(false);
  const [contentQuery, setContentQuery] = useState("");
  const [contentLoading, setContentLoading] = useState(false);
  const [contentError, setContentError] = useState<string | null>(null);
  const [contentPayload, setContentPayload] = useState<AgentSessionContentSearchPayload | null>(null);
  const contentReqRef = useRef(0);

  const listReqRef = useRef(0);

  // v20 W3：根容器用于删除成功后在本 feature 范围内找列表首项还焦；
  // selectedRef 让删除在途 await 之后仍能读到「用户是否已切走」（A2-13 竞态保护的焦点侧补充）。
  const tabRootRef = useRef<HTMLDivElement | null>(null);
  const selectedRef = useRef<AgentSessionMeta | null>(selected);
  useEffect(() => {
    selectedRef.current = selected;
  }, [selected]);

  // 列表加载：请求序号忽略过期响应（刷新 / 卸载竞态）。
  const loadList = useCallback(async () => {
    const reqId = ++listReqRef.current;
    setListLoading(true);
    setListError(null);
    try {
      const result = await listAgentSessions();
      if (reqId !== listReqRef.current) return;
      const next = result.sessions ?? [];
      setSessions(next);
      setProviders(result.providers ?? []);
      setProjectGroups(result.projectGroups ?? []);
      setLedgerWarning(result.warning ?? null);
      onCountChange?.(next.length);
      // 刷新后同步选中项的标题 / 时间等元数据；若已被删除则保留旧对象（消息区会报错）。
      setSelected((prev) => {
        if (!prev) return prev;
        const match = next.find((item) => sessionKey(item) === sessionKey(prev));
        return match ?? prev;
      });
    } catch (error) {
      if (reqId !== listReqRef.current) return;
      setListError(error instanceof Error ? error.message : "加载会话列表失败");
    } finally {
      if (reqId === listReqRef.current) setListLoading(false);
    }
  }, [onCountChange]);

  useEffect(() => {
    void loadList();
  }, [loadList]);

  // 选中会话的消息加载：cancelled 标记忽略过期响应；msgReloadKey 用于错误重试。
  useEffect(() => {
    if (!selected || !selected.sourcePath) {
      setMessages([]);
      setMessagesError(null);
      setMessagesLoading(false);
      return;
    }
    const providerId = selected.providerId;
    const sourcePath = selected.sourcePath;
    let cancelled = false;
    setMessagesLoading(true);
    setMessagesError(null);
    setMessages([]);
    // sessionId 仅 OpenCode 等 SQLite 来源需要（库内会话标识）；jsonl 来源后端按 sourcePath 解析，透传无害。
    getAgentSessionMessages(providerId, sourcePath, { sessionId: selected.sessionId })
      .then((result) => {
        if (cancelled) return;
        setMessages(normalizeMessages(result.messages ?? []));
      })
      .catch((error: unknown) => {
        if (cancelled) return;
        setMessagesError(error instanceof Error ? error.message : "读取会话消息失败");
      })
      .finally(() => {
        if (!cancelled) setMessagesLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [selected, msgReloadKey]);

  const filteredSessions = useMemo(
    () => filterSessions(sessions, query, providerFilter),
    [sessions, query, providerFilter],
  );
  const providerCounts = useMemo(() => buildProviderCounts(sessions, providers), [sessions, providers]);
  const groups = useMemo(
    () => groupSessionsByProvider(filteredSessions, providers),
    [filteredSessions, providers],
  );

  const selectedKey = selected ? sessionKey(selected) : "";

  const handleSelect = useCallback((session: AgentSessionMeta) => {
    setSelected(session);
    // 选中其它会话时关闭删除抽屉（含删除在途的合成点击场景）；错误状态一并重置。
    setConfirmDelete(false);
    setDeleteError(null);
    setResumeTerminalError(null);
  }, []);

  // S1 空态「清除搜索与筛选」：搜索词与 provider 过滤状态均由本容器持有，统一在此重置。
  const handleClearSessionFilters = useCallback(() => {
    setQuery("");
    setProviderFilter(ALL_PROVIDERS);
  }, []);

  // D3.1 正文搜索：构造请求（复用当前 provider 过滤）、竞态忽略过期响应、真实错误上抛展示。
  const runContentSearch = useCallback(async (queryOverride?: string) => {
    const request = buildContentSearchRequest(queryOverride ?? contentQuery, providerFilter);
    if (!request) {
      setContentError("请输入要搜索的正文关键词");
      setContentPayload(null);
      return;
    }
    const reqId = ++contentReqRef.current;
    setContentLoading(true);
    setContentError(null);
    try {
      const payload = await searchAgentSessionsContent(request);
      if (reqId !== contentReqRef.current) return;
      setContentPayload(payload);
    } catch (error) {
      if (reqId !== contentReqRef.current) return;
      setContentError(error instanceof Error ? error.message : "正文搜索失败");
      setContentPayload(null);
    } finally {
      if (reqId === contentReqRef.current) setContentLoading(false);
    }
  }, [contentQuery, providerFilter]);

  // 开关切换；关闭时作废在途请求并清空结果，避免残留命中。
  const toggleContentSearch = useCallback(() => {
    setContentActive((active) => !active);
  }, []);

  useEffect(() => {
    if (contentActive) return;
    contentReqRef.current += 1;
    setContentLoading(false);
    setContentError(null);
    setContentPayload(null);
    setContentQuery("");
  }, [contentActive]);

  // 点击命中：优先选中已加载列表中的完整 meta；否则用命中字段构造最小 meta，
  // 详情区按 providerId/sourcePath/sessionId 拉取消息（不造假，字段均来自后端命中）。
  const handleSelectContentHit = useCallback((hit: AgentSessionContentHit) => {
    const existing = findSessionForHit(hit, sessions);
    if (existing) {
      handleSelect(existing);
      return;
    }
    handleSelect({
      providerId: hit.providerId,
      sessionId: hit.sessionId,
      title: hit.title || hit.sessionId,
      sourcePath: hit.sourcePath,
    });
  }, [sessions, handleSelect]);

  const handleCopyResume = useCallback(async () => {
    if (!selected) return;
    const command = resumeCommandFor(selected);
    if (!command) {
      toast.error("该 provider 暂不支持生成续跑命令");
      return;
    }
    if (!navigator.clipboard?.writeText) {
      toast.error("当前环境不支持剪贴板复制");
      return;
    }
    setCopying(true);
    try {
      await navigator.clipboard.writeText(command);
      toast.success("续跑命令已复制到剪贴板");
    } catch {
      toast.error("复制失败，请手动选择命令复制");
    } finally {
      setCopying(false);
    }
  }, [selected]);

  // 桌面「在终端中续跑」：调用宿主命令在新终端窗口拉起；失败（含 webui 守卫拒绝、
  // wt/powershell 拉起失败、cwd 缺失等）时自动降级为复制续跑命令并提示原因，
  // 对齐参考 cc-switch SessionManagerPage.tsx:499-525 的失败兜底语义。
  const handleResumeInTerminal = useCallback(async () => {
    if (!selected) return;
    const command = resumeCommandFor(selected);
    if (!command) {
      toast.error("该 provider 暂不支持生成续跑命令");
      return;
    }
    if (selected.indexOnly) {
      toast.error("索引-only 会话不支持终端一键续跑");
      return;
    }
    setResumeTerminalLoading(true);
    setResumeTerminalError(null);
    try {
      const result = await resumeAgentSessionInTerminal({
        providerId: selected.providerId,
        sessionId: selected.sessionId,
      });
      toast.success(
        `已在终端中打开续跑窗口${result?.terminal ? `（${result.terminal}）` : ""}`,
      );
    } catch (error) {
      const reason = error instanceof Error ? error.message : String(error);
      let copied = false;
      try {
        if (navigator.clipboard?.writeText) {
          await navigator.clipboard.writeText(command);
          copied = true;
        }
      } catch {
        copied = false;
      }
      const message = copied
        ? `终端拉起失败，已自动复制续跑命令：${reason}`
        : `终端拉起失败：${reason}；请手动复制续跑命令`;
      setResumeTerminalError(message);
      toast.error(message);
    } finally {
      setResumeTerminalLoading(false);
    }
  }, [selected]);

  // 复制会话工作目录（FR-10）：真实写剪贴板，不 spawn、不臆造终端入口。
  const handleCopyProjectDir = useCallback(async () => {
    if (!selected?.projectDir) return;
    if (!navigator.clipboard?.writeText) {
      toast.error("当前环境不支持剪贴板复制");
      return;
    }
    try {
      await navigator.clipboard.writeText(selected.projectDir);
      toast.success("会话目录已复制到剪贴板");
    } catch {
      toast.error("复制失败，请手动选择路径复制");
    }
  }, [selected]);

  // 前端生成 Markdown（模型 / 时间 / 工具摘要），Blob 下载到本地；不 spawn、不打开终端。
  const handleExportMarkdown = useCallback(() => {
    if (!selected) return;
    try {
      const markdown = buildSessionMarkdown({
        title: selected.title || selected.sessionId,
        sessionId: selected.sessionId,
        scope: selected.providerId,
        client: providerLabel(selected.providerId, providers),
        project: selected.projectDir ?? undefined,
        updatedAt: selected.lastActiveAt ?? undefined,
        messages: messages.map((message) => ({
          role: message.role,
          ts: message.ts,
          model: message.model,
          text: message.text,
          blocks: message.blocks,
        })),
      });
      const filename = markdownFileName(selected.title || selected.sessionId, selected.sessionId);
      downloadMarkdownFile(filename, markdown);
      toast.success(`已导出 Markdown：${filename}（只写本地）`);
    } catch (error) {
      toast.error(`Markdown 导出失败：${error instanceof Error ? error.message : String(error)}`);
    }
  }, [selected, messages, providers]);

  // 打开删除确认抽屉（不调用 API）；删除目标始终是当前选中会话。
  const handleRequestDelete = useCallback(() => {
    if (!selected || !selected.sourcePath) {
      toast.error("缺少会话文件路径，无法删除");
      return;
    }
    setDeleteError(null);
    setConfirmDelete(true);
  }, [selected]);

  // 取消 / 关闭抽屉：删除在途时禁止关闭（按钮禁用 + V4Drawer onClose 守卫），避免状态悬空。
  const handleCancelDelete = useCallback(() => {
    if (deleting) return;
    setConfirmDelete(false);
    setDeleteError(null);
  }, [deleting]);

  // 确认删除：deleting 单飞锁防重复提交；保留 A2-13 选中竞态保护（在途切走不清空新选中）。
  const handleConfirmDelete = useCallback(async () => {
    const target = selected;
    if (!target || !target.sourcePath) {
      toast.error("缺少会话文件路径，无法删除");
      return;
    }
    if (deleting) return;
    setDeleting(true);
    setDeleteError(null);
    try {
      const result = await deleteAgentSession({
        providerId: target.providerId,
        sessionId: target.sessionId,
        sourcePath: target.sourcePath,
      });
      if (result.success) {
        toast.success("会话已删除");
        // A2-13：仅当当前选中仍是被删目标时才清空，避免删除在途时用户已切到其它会话却被清空。
        setSelected((current) =>
          current && current.sessionId === target.sessionId && current.sourcePath === target.sourcePath
            ? null
            : current,
        );
        setConfirmDelete(false);
        setDeleteError(null);
        await loadList();
        // 成功且当前选中被清空：原「删除」触发按钮已随详情空态卸载，焦点回到列表首项；
        // 若用户在删除在途切到了其它会话（selectedRef 非空且不是目标），不抢焦点——
        // V4Drawer 关闭还焦会把焦点还给新选中会话的删除按钮。
        const currentAfter = selectedRef.current;
        const switchedAway =
          !!currentAfter &&
          (currentAfter.sessionId !== target.sessionId || currentAfter.sourcePath !== target.sourcePath);
        if (!switchedAway) {
          window.setTimeout(() => {
            const root = tabRootRef.current;
            const firstRow = root?.querySelector<HTMLElement>('[data-role="agent-session-row"]');
            if (firstRow) {
              firstRow.focus();
            } else {
              root
                ?.querySelector<HTMLInputElement>('[data-role="ag-sessions-search-input"]')
                ?.focus();
            }
          }, 0);
        }
      } else {
        // 业务失败：抽屉保持打开，内联 role=alert 持久报错，确认按钮可再次点击重试。
        const message = result.error || "删除失败";
        setDeleteError(message);
        toast.error(message);
      }
    } catch (error) {
      // 网络 / 异常失败：同样保留抽屉与已填上下文，允许重试。
      const message = error instanceof Error ? error.message : "删除失败";
      setDeleteError(message);
      toast.error(message);
    } finally {
      setDeleting(false);
    }
  }, [selected, deleting, loadList]);

  return (
    <div
      ref={tabRootRef}
      data-role="agent-sessions-tab"
      style={{ display: "flex", flexWrap: "wrap", gap: 12, alignItems: "flex-start" }}
    >
      {/* 左侧：会话列表 */}
      <SessionListPane
        sessions={sessions}
        providers={providers}
        projectGroups={projectGroups}
        listLoading={listLoading}
        listError={listError}
        ledgerWarning={ledgerWarning}
        query={query}
        providerFilter={providerFilter}
        providerCounts={providerCounts}
        filteredSessions={filteredSessions}
        groups={groups}
        viewMode={viewMode}
        onViewModeChange={setViewMode}
        selectedKey={selectedKey}
        onQueryChange={setQuery}
        onProviderFilterChange={setProviderFilter}
        onSelect={handleSelect}
        onReload={() => void loadList()}
        onClearFilters={handleClearSessionFilters}
        contentSearch={{
          active: contentActive,
          query: contentQuery,
          loading: contentLoading,
          error: contentError,
          payload: contentPayload,
          selectedKey,
        }}
        onContentQueryChange={setContentQuery}
        onContentSubmit={() => void runContentSearch()}
        onContentToggle={toggleContentSearch}
        onContentSelectHit={handleSelectContentHit}
      />

      {/* 右侧：消息阅读区 */}
      <SessionDetailPane
        selected={selected}
        providers={providers}
        messages={messages}
        messagesLoading={messagesLoading}
        messagesError={messagesError}
        confirmDelete={confirmDelete}
        deleting={deleting}
        deleteError={deleteError}
        copying={copying}
        onExport={handleExportMarkdown}
        onCopyResume={handleCopyResume}
        onResumeInTerminal={() => void handleResumeInTerminal()}
        resumeTerminalLoading={resumeTerminalLoading}
        resumeTerminalError={resumeTerminalError}
        desktopAvailable={isDesktop()}
        onCopyProjectDir={handleCopyProjectDir}
        onRequestDelete={handleRequestDelete}
        onConfirmDelete={() => void handleConfirmDelete()}
        onCancelDelete={handleCancelDelete}
        onRetryMessages={() => setMsgReloadKey((key) => key + 1)}
      />
    </div>
  );
}
