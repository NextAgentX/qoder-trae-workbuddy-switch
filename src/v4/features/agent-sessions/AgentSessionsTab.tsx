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
import { deleteAgentSession, getAgentSessionMessages, listAgentSessions, resumeAgentSessionInTerminal } from "@/lib/api/agent-sessions";
import { isDesktop } from "@/lib/api/client/env";
import type {
  AgentProjectGroup,
  AgentSessionMeta,
  AgentSessionProviderInfo,
} from "@/lib/api/agent-sessions";
import { ALL_PROVIDERS, buildProviderCounts, filterSessions, groupSessionsByProvider } from "./filter";
import { resumeCommandFor, providerLabel } from "./format";
import { normalizeMessages, type NormalizedMessage } from "./blocks";
import { buildSessionMarkdown, downloadMarkdownFile, markdownFileName } from "./markdown";
import { SessionListPane, sessionKey } from "./SessionListPane";
import { SessionDetailPane } from "./SessionDetailPane";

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

  const [confirmDelete, setConfirmDelete] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [copying, setCopying] = useState(false);
  const [resumeTerminalLoading, setResumeTerminalLoading] = useState(false);
  const [resumeTerminalError, setResumeTerminalError] = useState<string | null>(null);

  const listReqRef = useRef(0);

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
    setConfirmDelete(false);
    setResumeTerminalError(null);
  }, []);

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

  const handleDelete = useCallback(async () => {
    if (!selected || !selected.sourcePath) {
      toast.error("缺少会话文件路径，无法删除");
      return;
    }
    if (!confirmDelete) {
      setConfirmDelete(true);
      return;
    }
    const target = selected;
    setDeleting(true);
    try {
      const result = await deleteAgentSession({
        providerId: target.providerId,
        sessionId: target.sessionId,
        sourcePath: target.sourcePath!,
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
        await loadList();
      } else {
        toast.error(result.error || "删除失败");
        setConfirmDelete(false);
      }
    } catch (error) {
      toast.error(error instanceof Error ? error.message : "删除失败");
      setConfirmDelete(false);
    } finally {
      setDeleting(false);
    }
  }, [selected, confirmDelete, loadList]);

  return (
    <div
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
        copying={copying}
        onExport={handleExportMarkdown}
        onCopyResume={handleCopyResume}
        onResumeInTerminal={() => void handleResumeInTerminal()}
        resumeTerminalLoading={resumeTerminalLoading}
        resumeTerminalError={resumeTerminalError}
        desktopAvailable={isDesktop()}
        onCopyProjectDir={handleCopyProjectDir}
        onDelete={handleDelete}
        onCancelDelete={() => setConfirmDelete(false)}
        onRetryMessages={() => setMsgReloadKey((key) => key + 1)}
      />
    </div>
  );
}
