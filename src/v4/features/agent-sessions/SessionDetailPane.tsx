// 「Agent 会话」tab —— 右侧消息阅读区：会话元信息、导出/复制/删除操作、删除确认、消息列表。
// 从 AgentSessionsTab.tsx 纯搬移；操作回调与消息数据由容器传入。

import { useMemo } from "react";

import { Chip, EmptyState, Icon, V4Drawer } from "../../ui";
import {
  basenameOfPath,
  resumeCommandFor,
  formatBytes,
  formatDateTime,
  formatRelativeTime,
  providerLabel,
  deleteRestrictionReason,
  isDeleteRestricted,
  deleteConfirmationCopy,
} from "./format";
import type { AgentSessionMeta, AgentSessionProviderInfo } from "@/lib/api/agent-sessions";
import { formatSessionUsage, summarizeSessionUsage, type NormalizedMessage } from "./blocks";
import { MessageRow } from "./SessionMessageBlocks";

export interface SessionDetailPaneProps {
  selected: AgentSessionMeta | null;
  providers: AgentSessionProviderInfo[];
  messages: NormalizedMessage[];
  messagesLoading: boolean;
  messagesError: string | null;
  /** 删除确认抽屉是否打开（v20 W3：由内联二次确认改为 V4Drawer）。 */
  confirmDelete: boolean;
  /** 删除请求在途：确认按钮禁用 + 文案切换，抽屉关闭被守卫。 */
  deleting: boolean;
  /** 删除失败的持久内联错误（抽屉内 role=alert，可重试）。 */
  deleteError: string | null;
  copying: boolean;
  onExport: () => void;
  onCopyResume: () => void;
  onResumeInTerminal: () => void;
  resumeTerminalLoading: boolean;
  resumeTerminalError: string | null;
  desktopAvailable: boolean;
  onCopyProjectDir: () => void;
  /** 点击「删除」打开确认抽屉（不调用 API）。 */
  onRequestDelete: () => void;
  /** 抽屉内「确认删除」：真正调用删除 API（容器内有单飞 / 竞态保护）。 */
  onConfirmDelete: () => void;
  onCancelDelete: () => void;
  onRetryMessages: () => void;
}

export function SessionDetailPane({
  selected,
  providers,
  messages,
  messagesLoading,
  messagesError,
  confirmDelete,
  deleting,
  deleteError,
  copying,
  onExport,
  onCopyResume,
  onResumeInTerminal,
  resumeTerminalLoading,
  resumeTerminalError,
  desktopAvailable,
  onCopyProjectDir,
  onRequestDelete,
  onConfirmDelete,
  onCancelDelete,
  onRetryMessages,
}: SessionDetailPaneProps) {
  const resumeCmd = selected ? resumeCommandFor(selected) : null;
  const resumeable = resumeCmd !== null;
  // 会话级 token 用量：仅汇总已加载消息里真实上报的 meta.tokens；无上报时为 null（诚实空态）。
  const usageSummary = useMemo(() => summarizeSessionUsage(messages), [messages]);
  const usageLine = formatSessionUsage(usageSummary);
  const deleteCopy = selected ? deleteConfirmationCopy(selected.providerId, selected.sourcePath) : null;
  return (
    <section
      className="card as-detail-pane"
      style={{ flex: "2 1 440px", minWidth: 320, display: "flex", flexDirection: "column" }}
    >
      {!selected ? (
        <div style={{ padding: "24px 16px" }}>
          <EmptyState
            icon="message"
            title="选择左侧会话查看消息"
            desc="聚合多个本地 Agent 客户端的会话；工具调用与结果可折叠展开，受客户端自管的会话需在客户端内删除。"
          />
        </div>
      ) : (
        <>
          <div className="card-head" style={{ flexWrap: "wrap", gap: 8 }}>
            <div style={{ minWidth: 0, flex: "1 1 260px" }}>
              <h3 className="as-detail-title as-wrap" title={selected.title || selected.sessionId}>
                {selected.title || selected.sessionId}
              </h3>
              <div style={{ display: "flex", flexWrap: "wrap", gap: 6, alignItems: "center", marginTop: 6 }}>
                <span
                  data-role="agent-session-provider"
                  data-provider={selected.providerId}
                  style={{ display: "inline-flex" }}
                >
                  <Chip info>{providerLabel(selected.providerId, providers)}</Chip>
                </span>
                {selected.model ? (
                  <span
                    className="chip outline mono"
                    data-role="agent-session-model"
                    title={`会话模型：${selected.model}`}
                  >
                    {selected.model}
                  </span>
                ) : null}
                {selected.projectDir ? (
                  <span
                    className="tiny as-detail-meta-project"
                    title={selected.projectDir}
                    style={{ display: "inline-flex", gap: 4, alignItems: "center" }}
                  >
                    <Icon name="file" size={11} />
                    {basenameOfPath(selected.projectDir)}
                  </span>
                ) : null}
                {selected.lastActiveAt ? (
                  <span className="tiny">
                    {formatRelativeTime(selected.lastActiveAt)} · {formatDateTime(selected.lastActiveAt)}
                  </span>
                ) : null}
                {typeof selected.messageCount === "number" ? (
                  <span className="tiny v20-num">{selected.messageCount} 条消息</span>
                ) : null}
                {typeof selected.sizeBytes === "number" && selected.sizeBytes > 0 ? (
                  <span className="tiny v20-num" data-role="agent-session-size" title="主会话文件大小">
                    {formatBytes(selected.sizeBytes)}
                  </span>
                ) : null}
              </div>
              {usageLine ? (
                <div
                  className="tiny v20-num"
                  data-role="agent-session-usage"
                  title="由已加载消息的 meta.tokens 汇总；费用需定价表，本页不计算金额"
                  style={{ marginTop: 6, color: "var(--muted-fg)" }}
                >
                  {usageLine}
                </div>
              ) : !messagesLoading && !selected.indexOnly ? (
                <div className="tiny" data-role="agent-session-usage-empty" style={{ marginTop: 6, color: "var(--muted-fg)", opacity: 0.85 }}>
                  本会话未上报 token 用量（该客户端解析器未提取 usage）；不做估算。
                </div>
              ) : null}
              {selected.sourcePath ? (
                <div
                  className="tiny mono as-wrap as-detail-path"
                  data-role="agent-session-source-path"
                  title={selected.sourcePath}
                >
                  {selected.sourcePath}
                </div>
              ) : null}
              <ContinuityAnchor selected={selected} />
            </div>
            <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
              <button
                type="button"
                className="btn sm"
                data-act="export-agent-session-md"
                    onClick={onExport}
                    title="前端生成 Markdown（模型 / 时间 / 工具摘要）并下载"
                  >
                    <Icon name="file" size={12} />
                    导出 Markdown
                  </button>
                  {selected.projectDir ? (
                    <button
                      type="button"
                      className="btn sm"
                      data-act="copy-project-dir"
                      onClick={onCopyProjectDir}
                      title={`复制会话工作目录：${selected.projectDir}`}
                    >
                      <Icon name="copy" size={12} />
                      复制会话目录
                    </button>
                  ) : null}
                  {resumeable ? (
                    <div style={{ display: "flex", flexDirection: "column", gap: 4, alignItems: "flex-start" }}>
                      <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
                        <button
                          type="button"
                          className="btn sm"
                          onClick={() => void onCopyResume()}
                          disabled={copying}
                          title={`复制续跑命令：${resumeCmd ?? ""}`}
                        >
                          <Icon name="copy" size={12} />
                          {copying ? "复制中…" : "复制续跑命令"}
                        </button>
                        {!selected.indexOnly ? (
                          <button
                            type="button"
                            className="btn sm primary"
                            data-act="resume-in-terminal"
                            onClick={onResumeInTerminal}
                            disabled={resumeTerminalLoading}
                            title="在本机新终端窗口中运行续跑命令（命令由后端按会话现算）"
                          >
                            <Icon name="terminal" size={12} />
                            {resumeTerminalLoading ? "正在拉起终端…" : "在终端中续跑"}
                          </button>
                        ) : null}
                      </div>
                      {resumeTerminalError ? (
                        <span
                          className="tiny"
                          data-role="resume-terminal-error"
                          style={{ color: "var(--danger-fg, #d33)" }}
                        >
                          {resumeTerminalError}
                        </span>
                      ) : null}
                      <span
                        className="tiny"
                        data-role="agent-session-resume-hint"
                        style={{ color: "var(--muted-fg)" }}
                      >
                        {selected.indexOnly
                          ? "索引-only 会话无本地转录正文，暂不支持终端一键续跑；可复制续跑命令后在终端粘贴。"
                          : desktopAvailable
                            ? "桌面端将在新终端窗口中运行续跑命令；若终端拉起失败，会自动复制命令供粘贴。"
                            : "当前为 Web/演示环境，无法在本机打开终端；请复制续跑命令后粘贴到终端运行。"}
                      </span>
                    </div>
                  ) : (
                    <span
                      className="chip outline"
                      title="该客户端暂无稳定的 CLI 续跑契约，请在对应客户端内打开会话"
                      style={{ cursor: "default" }}
                    >
                      客户端内续跑
                    </span>
                  )}
              {isDeleteRestricted(selected.providerId) ? (
                <span
                  className="chip outline"
                  title={deleteRestrictionReason(selected.providerId) ?? undefined}
                  style={{ cursor: "default" }}
                >
                  客户端内删除
                </span>
              ) : (
                <button
                  type="button"
                  className="btn sm danger"
                  data-act="request-delete-agent-session"
                  onClick={onRequestDelete}
                  title="删除该会话文件（需在确认抽屉中二次确认）"
                >
                  <Icon name="trash" size={12} />
                  删除
                </button>
              )}
            </div>
          </div>

          <div style={{ padding: "0 14px 14px", display: "flex", flexDirection: "column", gap: 10 }}>
            <div
              className="as-messages-scroll"
              aria-busy={messagesLoading}
              style={{
                display: "flex",
                flexDirection: "column",
                gap: 10,
                maxHeight: "calc(100vh - 280px)",
                minHeight: 300,
                overflowY: "auto",
                paddingRight: 2,
              }}
            >
              {selected.indexOnly ? (
                <div className="notice" data-role="agent-session-index-only">
                  <b>仅索引摘要，无本地转录正文</b>
                  <div style={{ margin: "6px 0" }}>
                    该会话只存在于客户端索引库（conversation_summaries.db），本机没有可展开的转录文件；请在对应客户端内打开查看完整对话。
                  </div>
                  {selected.summary ? (
                    <div className="tiny" style={{ color: "var(--muted-fg)" }}>
                      {selected.summary}
                    </div>
                  ) : null}
                </div>
              ) : messagesLoading ? (
                <div className="as-messages-skeleton" role="status" aria-label="正在读取会话消息">
                  <div className="v20-skeleton" style={{ height: 14, width: "72%" }} />
                  <div className="v20-skeleton" style={{ height: 12, width: "92%" }} />
                  <div className="v20-skeleton" style={{ height: 12, width: "84%" }} />
                  <div className="v20-skeleton" style={{ height: 14, width: "60%" }} />
                  <div className="v20-skeleton" style={{ height: 12, width: "88%" }} />
                </div>
              ) : messagesError ? (
                <div className="notice warn">
                  <b>消息读取失败</b>
                  <div style={{ margin: "6px 0 8px" }}>{messagesError}</div>
                  <button type="button" className="btn sm primary" onClick={onRetryMessages}>
                    <Icon name="refresh" size={12} />
                    重试
                  </button>
                </div>
              ) : messages.length === 0 ? (
                <EmptyState icon="message" title="该会话没有可显示的消息" desc="可能是纯元数据会话，或消息格式暂未被解析。" />
              ) : (
                messages.map((message, index) => (
                  <MessageRow key={`${message.id ?? message.turnId ?? "m"}-${index}`} message={message} />
                ))
              )}
            </div>
          </div>

          {/* v20 W3：删除确认抽屉（焦点陷阱 / Esc / 关闭还焦 / 滚动锁由 V4Drawer 统一提供）。 */}
          {confirmDelete && selected ? (
            <V4Drawer
              title="删除会话"
              data-role="agent-session-delete-drawer"
              closeDisabled={deleting}
              busy={deleting}
              onClose={() => {
                // 删除在途时禁止 Esc / 遮罩 / 关闭按钮关闭，避免请求悬空与状态不一致。
                if (!deleting) onCancelDelete();
              }}
              footer={
                <>
                  <button
                    type="button"
                    className="btn"
                    onClick={onCancelDelete}
                    disabled={deleting}
                    data-act="cancel-delete-agent-session"
                  >
                    取消
                  </button>
                  <button
                    type="button"
                    className="btn danger"
                    data-act="confirm-delete-agent-session"
                    onClick={() => void onConfirmDelete()}
                    disabled={deleting}
                    aria-busy={deleting}
                  >
                    <Icon name="trash" size={12} />
                    {deleting ? "删除中…" : "确认删除"}
                  </button>
                </>
              }
            >
              <div className="as-delete-info">
                <div className="as-delete-row">
                  <span className="as-delete-label">会话名称</span>
                  <span className="as-delete-value as-wrap" data-role="agent-session-delete-name">
                    {selected.title || selected.sessionId}
                  </span>
                </div>
                <div className="as-delete-row">
                  <span className="as-delete-label">所属项目</span>
                  <span className="as-delete-value as-wrap" data-role="agent-session-delete-project">
                    {selected.projectDir || "未记录项目目录（仅会话文件路径）"}
                  </span>
                </div>
                <div className="as-delete-row">
                  <span className="as-delete-label">会话文件路径</span>
                  <span className="as-delete-value mono as-wrap" data-role="agent-session-delete-path">
                    {selected.sourcePath || selected.sessionId}
                  </span>
                </div>
              </div>

              <div className="as-delete-impact" role="note">
                <Icon name="warn" size={14} />
                <span>将同时删除本地会话文件，不可恢复。</span>
              </div>

              {deleteCopy?.sidecarNote ? (
                <div className="tiny as-delete-sidecar" data-role="agent-session-delete-sidecar">
                  {deleteCopy.sidecarNote}
                </div>
              ) : null}
              {deleteCopy?.permanentNote ? (
                <div className="tiny as-delete-permanent">{deleteCopy.permanentNote}</div>
              ) : null}

              {deleteError ? (
                <div className="notice warn as-delete-error" role="alert" data-role="agent-session-delete-error">
                  <b>删除失败</b>
                  <div style={{ margin: "6px 0 0" }}>{deleteError}</div>
                  <div className="tiny" style={{ marginTop: 6 }}>
                    可点击「确认删除」重试；若文件被占用，请先关闭对应 Agent 客户端后再试。
                  </div>
                </div>
              ) : null}
            </V4Drawer>
          ) : null}
        </>
      )}
    </section>
  );
}

/**
 * 会话连续性锚点（结合 magpie 会话身份 / 粘性思路落地的只读呈现）：
 * 把可从本地记录读到的连续性要素（工作目录、模型、最近活跃、续跑命令可用性）集中展示；
 * 身份关联口径诚实标注：会话 ↔ 账号只依据本地记录字段匹配，切号不自动迁移历史。
 */
function ContinuityAnchor({ selected }: { selected: AgentSessionMeta }) {
  const anchors: string[] = [];
  anchors.push(
    selected.projectDir ? `工作目录 ${basenameOfPath(selected.projectDir)}` : "工作目录未记录",
  );
  if (selected.model) anchors.push(`模型 ${selected.model}`);
  if (selected.lastActiveAt) anchors.push(`最近 ${formatRelativeTime(selected.lastActiveAt)}`);
  anchors.push(resumeCommandFor(selected) ? "可续跑" : "无续跑命令");

  return (
    <div
      data-role="agent-session-continuity"
      style={{ marginTop: 6, display: "flex", flexDirection: "column", gap: 3 }}
    >
      <div className="tiny" style={{ color: "var(--muted-fg)" }}>
        连续性：{anchors.join(" · ")}
      </div>
      <div className="tiny" style={{ color: "var(--muted-fg)", opacity: 0.85 }}>
        会话与账号的关联仅依据本地记录字段；切换账号不会自动迁移历史会话。
      </div>
    </div>
  );
}
