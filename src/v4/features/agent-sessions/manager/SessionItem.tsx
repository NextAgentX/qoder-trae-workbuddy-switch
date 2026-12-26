// 工作流 B · 会话列表行（对照 cc-switch SessionItem.tsx）。
// 主行固定 56px 高，便于虚拟列表按固定高度窗口化；正文额外摘录由父级拆成独立行。
// 交互：整行点击打开、选择模式勾选、hover 快捷恢复/复制、更多菜单（复制 ID/源路径/删除）。

import { memo, useEffect, useRef, useState } from "react";
import { Icon } from "../../../ui";
import type { AgentSessionContentHit, AgentSessionMeta } from "@/lib/api/agent-sessions";
import {
  canDeleteSession,
  deleteBlockedReason,
  findTextMatches,
  formatRelativeTime,
  formatSessionTitle,
  formatShortDateTime,
  getBaseName,
  getSessionKey,
  getSessionLastText,
  isArchivedSession,
  type TextMatchRange,
} from "./session-manager-utils";
import { AppGlyph } from "./AppGlyph";

/* ---------------- 高亮文本 ---------------- */

export function HighlightedText({
  text,
  query,
  ranges,
}: {
  text: string;
  query?: string;
  ranges?: TextMatchRange[];
}) {
  const matches = ranges ?? (query ? findTextMatches(text, query) : []);
  if (matches.length === 0) return <>{text}</>;
  const parts: React.ReactNode[] = [];
  let cursor = 0;
  matches.forEach((range, i) => {
    if (range.start > cursor) parts.push(text.slice(cursor, range.start));
    parts.push(
      <mark key={i} className="sm-hl">
        {text.slice(range.start, range.end)}
      </mark>,
    );
    cursor = range.end;
  });
  if (cursor < text.length) parts.push(text.slice(cursor));
  return <>{parts}</>;
}

/* ---------------- 正文摘录行（额外命中） ---------------- */

export function SessionSnippetRow({
  text,
  query,
  messageIndex,
  showAppIcon,
  onOpenAt,
}: {
  text: string;
  query?: string;
  messageIndex: number;
  showAppIcon: boolean;
  onOpenAt?: (messageIndex: number) => void;
}) {
  return (
    <button
      type="button"
      className="sm-snippet-row"
      style={{ paddingInlineStart: showAppIcon ? 66 : 42 }}
      title={text}
      onClick={() => onOpenAt?.(messageIndex)}
    >
      <HighlightedText text={text} query={query} />
    </button>
  );
}

/* ---------------- 主行 ---------------- */

export interface SessionItemProps {
  session: AgentSessionMeta;
  showAppIcon: boolean;
  showDir: boolean;
  selectionMode: boolean;
  isChecked: boolean;
  searchQuery?: string;
  contentHit?: AgentSessionContentHit;
  launchTerminal: string | null;
  bordered: boolean;
  openButtonId: string;
  /** 稳定回调：父级用 useCallback 持有，命中会话对象由本组件回传。 */
  onOpen: (session: AgentSessionMeta) => void;
  /** 点击正文摘录时按 messageIndex 精确打开阅读器并滚动定位。 */
  onOpenAtMessage: (session: AgentSessionMeta, messageIndex: number) => void;
  onToggleChecked: (key: string, checked: boolean) => void;
  onStartSelect: (session: AgentSessionMeta) => void;
  onLaunch: (session: AgentSessionMeta) => void;
  onCopyResume: (session: AgentSessionMeta) => void;
  onCopyId: (session: AgentSessionMeta) => void;
  onCopySource: (session: AgentSessionMeta) => void;
  /** 在系统文件管理器中显示源文件（桌面专属；非桌面由父级降级复制路径）。 */
  onRevealSource: (session: AgentSessionMeta) => void;
  onDelete: (session: AgentSessionMeta) => void;
}

export const SessionItem = memo(function SessionItem({
  session,
  showAppIcon,
  showDir,
  selectionMode,
  isChecked,
  searchQuery,
  contentHit,
  launchTerminal,
  bordered,
  openButtonId,
  onOpen,
  onOpenAtMessage,
  onToggleChecked,
  onStartSelect,
  onLaunch,
  onCopyResume,
  onCopyId,
  onCopySource,
  onRevealSource,
  onDelete,
}: SessionItemProps) {
  const [menuOpen, setMenuOpen] = useState(false);
  const menuRef = useRef<HTMLDivElement>(null);

  const key = getSessionKey(session);
  const title = formatSessionTitle(session);
  const untitled = !session.title && !session.projectDir;
  const lastText = getSessionLastText(session);
  const primarySnippet = contentHit?.snippets[0];
  const snippet = primarySnippet?.text;
  const archived = isArchivedSession(session);
  const deletable = canDeleteSession(session);
  const blocked = selectionMode && !deletable;
  const hasCommand = Boolean(session.resumeCommand);
  const lastActive = session.lastActiveAt ?? session.createdAt;
  const dirName = session.projectDir ? getBaseName(session.projectDir) : "未知目录";
  const hasMeta = showDir || Boolean(snippet || lastText) || archived || blocked;
  const deleteReason = !deletable ? deleteBlockedReason(session) : null;

  useEffect(() => {
    if (!menuOpen) return;
    const onDown = (event: MouseEvent) => {
      if (menuRef.current && !menuRef.current.contains(event.target as Node)) setMenuOpen(false);
    };
    document.addEventListener("mousedown", onDown);
    return () => document.removeEventListener("mousedown", onDown);
  }, [menuOpen]);

  const tip = [
    title,
    snippet ?? lastText,
    `最近活跃 ${formatRelativeTime(lastActive) || "-"} · 创建 ${formatShortDateTime(session.createdAt) || "-"}`,
  ]
    .filter(Boolean)
    .join("\n");

  return (
    <div
      className={`sm-row${bordered ? " sm-row-bordered" : ""}${menuOpen ? " sm-row-menu-open" : ""}`}
      title={tip}
    >
      {selectionMode ? (
        <input
          type="checkbox"
          className="sm-row-check"
          checked={isChecked}
          disabled={!deletable}
          aria-label={`选择 ${title}`}
          onChange={(event) => deletable && onToggleChecked(key, event.target.checked)}
        />
      ) : (
        <>
          <button
            type="button"
            id={openButtonId}
            aria-label={title}
            className="sm-row-open"
            onClick={() => onOpen(session)}
          />
          <input
            type="checkbox"
            tabIndex={-1}
            className="sm-row-check sm-row-check-hover"
            aria-label={`选择 ${title}`}
            onChange={() => onStartSelect(session)}
          />
        </>
      )}

      <div className="sm-row-main">
        <div className="sm-row-title-line">
          {showAppIcon ? <AppGlyph app={session.providerId} size={18} /> : null}
          <span className={`sm-row-title${untitled ? " sm-row-title-mono" : ""}`}>
            <HighlightedText text={title} query={searchQuery} />
          </span>
        </div>
        {hasMeta ? (
          <div className="sm-row-meta">
            {showDir ? (
              <>
                <Icon name="file" size={12} className="sm-row-dir-icon" />
                <span className="sm-row-dir">{dirName}</span>
                {snippet || lastText ? <span className="sm-row-dot">·</span> : null}
              </>
            ) : null}
            {snippet ? (
              typeof primarySnippet?.messageIndex === "number" ? (
                <button
                  type="button"
                  className="sm-row-snippet sm-row-snippet-btn"
                  title="点击定位到该消息"
                  onClick={() => onOpenAtMessage(session, primarySnippet.messageIndex as number)}
                >
                  正文：<HighlightedText text={snippet} query={searchQuery} />
                  {contentHit && contentHit.matchCount > 1 ? `（${contentHit.matchCount} 条消息命中）` : null}
                </button>
              ) : (
                <span className="sm-row-snippet">
                  正文：<HighlightedText text={snippet} query={searchQuery} />
                  {contentHit && contentHit.matchCount > 1 ? `（${contentHit.matchCount} 条消息命中）` : null}
                </span>
              )
            ) : lastText ? (
              <span className="sm-row-snippet">最后：{lastText}</span>
            ) : null}
            {archived ? <span className="sm-badge-archived">已归档</span> : null}
            {blocked ? <span className="sm-row-blocked">{deleteReason}</span> : null}
          </div>
        ) : null}
      </div>

      <div className="sm-row-side">
        <span className="sm-row-time">{formatRelativeTime(lastActive)}</span>
        {!selectionMode ? (
          <div className="sm-row-actions">
            {launchTerminal && hasCommand ? (
              <button
                type="button"
                className="sm-icon-btn"
                title={`在 ${launchTerminal} 中恢复`}
                aria-label={`在 ${launchTerminal} 中恢复 ${title}`}
                onClick={() => onLaunch(session)}
              >
                <Icon name="play" size={14} />
              </button>
            ) : null}
            {hasCommand ? (
              <button
                type="button"
                className="sm-icon-btn"
                title="复制恢复命令"
                aria-label={`复制「${title}」的恢复命令`}
                onClick={() => onCopyResume(session)}
              >
                <Icon name="copy" size={14} />
              </button>
            ) : null}
            <div className="sm-menu-wrap" ref={menuRef}>
              <button
                type="button"
                className="sm-icon-btn"
                title="更多操作"
                aria-label={`${title} 的更多操作`}
                aria-haspopup="menu"
                aria-expanded={menuOpen}
                onClick={() => setMenuOpen((v) => !v)}
              >
                <Icon name="more" size={15} />
              </button>
              {menuOpen ? (
                <div className="sm-menu" role="menu">
                  <button type="button" role="menuitem" onClick={() => { setMenuOpen(false); onCopyId(session); }}>
                    复制会话 ID
                  </button>
                  <button
                    type="button"
                    role="menuitem"
                    disabled={!session.sourcePath}
                    onClick={() => { setMenuOpen(false); onCopySource(session); }}
                  >
                    复制源文件路径
                  </button>
                  <button
                    type="button"
                    role="menuitem"
                    disabled={!session.sourcePath}
                    onClick={() => { setMenuOpen(false); onRevealSource(session); }}
                  >
                    在文件夹中显示
                  </button>
                  <div className="sm-menu-sep" />
                  <button
                    type="button"
                    role="menuitem"
                    className={deletable ? "sm-menu-danger" : "sm-menu-disabled"}
                    disabled={!deletable}
                    onClick={() => { setMenuOpen(false); onDelete(session); }}
                  >
                    删除…
                  </button>
                  {deleteReason ? <p className="sm-menu-hint">{deleteReason}</p> : null}
                </div>
              ) : null}
            </div>
          </div>
        ) : null}
      </div>
    </div>
  );
});
