// 工作流 B · 会话管理对话框（对照 cc-switch SessionDialogs.tsx）。
// SessionDeleteDialog：按应用写清「删了什么 / 没删什么」，永久删除不经废纸篓。
// SessionSourcesDialog：列出各应用会话默认来源位置。
// 自包含轻量模态（Esc / 点遮罩关闭 / 焦点入内），不依赖 shadcn Dialog 样式变量。

import { useEffect, useRef, useState, type ReactNode } from "react";
import type { AgentSessionIndexStatus, AgentSessionMeta } from "@/lib/api/agent-sessions";
import {
  APP_DISPLAY_NAME,
  SESSION_APP_IDS,
  SESSION_SOURCE_PATHS,
  appDisplayName,
  formatSessionTitle,
  isSessionAppId,
  type SessionAppId,
} from "./session-manager-utils";

/* ---------------- 通用模态外壳 ---------------- */

function SmModal({
  open,
  onClose,
  labelledBy,
  children,
  width = 480,
  alert = false,
}: {
  open: boolean;
  onClose: () => void;
  labelledBy?: string;
  children: ReactNode;
  width?: number;
  alert?: boolean;
}) {
  const panelRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.stopPropagation();
        onClose();
      }
    };
    window.addEventListener("keydown", onKey, true);
    const focusable = panelRef.current?.querySelector<HTMLElement>(
      "button, [href], input, select, textarea, [tabindex]:not([tabindex='-1'])",
    );
    focusable?.focus();
    return () => window.removeEventListener("keydown", onKey, true);
  }, [open, onClose]);

  if (!open) return null;
  return (
    <div
      className="sm-modal-overlay"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div
        ref={panelRef}
        className="sm-modal-panel"
        role={alert ? "alertdialog" : "dialog"}
        aria-modal="true"
        aria-labelledby={labelledBy}
        style={{ maxWidth: width }}
      >
        {children}
      </div>
    </div>
  );
}

/* ---------------- 删除确认 ---------------- */

export interface ArchiveSelectionInfo {
  status: string;
  query: string;
  hiddenCount: number;
}

interface SessionDeleteDialogProps {
  targets: AgentSessionMeta[] | null;
  archiveSelection?: ArchiveSelectionInfo;
  pending: boolean;
  onConfirm: () => void;
  onCancel: () => void;
}

function consequence(app: string): string {
  const name = isSessionAppId(app) ? APP_DISPLAY_NAME[app as SessionAppId] : app;
  switch (app) {
    case "claude":
      return "删除会话文件和同名附属目录。Claude Code 的 Agents 面板里可能还会留一条记录。";
    case "codex":
      return "只删除这一个会话文件。Codex 桌面版的任务列表里可能仍显示它，点开会提示无法继续。";
    case "grokbuild":
      return "删除这个会话的整个目录。";
    case "opencode":
      return "删除数据库中的这条会话记录（由 OpenCode 管理）。";
    default:
      return `从 ${name} 的本地记录中永久删除。`;
  }
}

export function SessionDeleteDialog({
  targets,
  archiveSelection,
  pending,
  onConfirm,
  onCancel,
}: SessionDeleteDialogProps) {
  const list = targets ?? [];
  const single = list.length === 1;

  const perApp = new Map<string, number>();
  list.forEach((session) => {
    perApp.set(session.providerId, (perApp.get(session.providerId) ?? 0) + 1);
  });
  const apps = [
    ...SESSION_APP_IDS.filter((app) => perApp.has(app)),
    ...Array.from(perApp.keys()).filter((app) => !isSessionAppId(app)),
  ];

  return (
    <SmModal open={list.length > 0} onClose={() => !pending && onCancel()} labelledBy="sm-delete-title" alert>
      <div className="sm-modal-head">
        <h3 id="sm-delete-title" className="sm-modal-title">
          {single
            ? `删除会话「${formatSessionTitle(list[0])}」？`
            : `删除 ${list.length} 个会话？`}
        </h3>
        <p className="sm-modal-desc">会从磁盘上永久删除，不经过废纸篓，无法撤销。</p>
        {archiveSelection && (
          <p className="sm-modal-desc sm-modal-archive">
            {archiveSelection.status}
            {archiveSelection.query ? (
              <>
                {" · "}
                <q>{archiveSelection.query}</q>
              </>
            ) : null}
            {" · "}已选 {list.length} 个会话
            {archiveSelection.hiddenCount > 0 ? ` · 其中 ${archiveSelection.hiddenCount} 个不在当前结果里` : null}
          </p>
        )}
      </div>

      <ul className="sm-delete-apps">
        {apps.map((app) => (
          <li key={app} className="sm-delete-app">
            <span className="sm-delete-app-name">
              {single ? appDisplayName(app) : `${appDisplayName(app)} ${perApp.get(app)} 个`}
            </span>
            <span className="sm-delete-app-consequence">：{consequence(app)}</span>
          </li>
        ))}
      </ul>

      <div className="sm-modal-actions">
        <button type="button" className="btn" disabled={pending} onClick={onCancel}>
          取消
        </button>
        <button type="button" className="btn danger" disabled={pending} onClick={onConfirm}>
          {pending ? "删除中…" : single ? "删除会话" : `删除 ${list.length} 个会话`}
        </button>
      </div>
    </SmModal>
  );
}

/* ---------------- 来源路径 ---------------- */

export function SessionSourcesDialog({ open, onClose }: { open: boolean; onClose: () => void }) {
  return (
    <SmModal open={open} onClose={onClose} labelledBy="sm-sources-title" width={540}>
      <div className="sm-modal-head">
        <h3 id="sm-sources-title" className="sm-modal-title">
          会话记录在哪里
        </h3>
        <p className="sm-modal-desc">
          Buddy Switch 从这些位置读取各 Agent 会话。Claude Desktop 没有单独的会话记录。
        </p>
      </div>
      <ul className="sm-sources-list">
        {SESSION_APP_IDS.map((app) => (
          <li key={app} className="sm-sources-row">
            <span className="sm-sources-app">{APP_DISPLAY_NAME[app]}</span>
            <span className="sm-sources-paths">
              {SESSION_SOURCE_PATHS[app].map((path) => (
                <code key={path} className="sm-sources-path">
                  {path}
                </code>
              ))}
            </span>
          </li>
        ))}
      </ul>
      <p className="sm-modal-note">在设置里改过配置目录的应用，按改过的目录读取。</p>
      <div className="sm-modal-actions">
        <button type="button" className="btn" autoFocus onClick={onClose}>
          关闭
        </button>
      </div>
    </SmModal>
  );
}

/* ---------------- 通用确认（刷新 / 批量删除失败等轻提示复用） ---------------- */

export function SmConfirmDialog({
  open,
  title,
  message,
  confirmText = "确认",
  cancelText = "取消",
  danger = false,
  pending = false,
  onConfirm,
  onCancel,
}: {
  open: boolean;
  title: string;
  message: ReactNode;
  confirmText?: string;
  cancelText?: string;
  danger?: boolean;
  pending?: boolean;
  onConfirm: () => void;
  onCancel: () => void;
}) {
  return (
    <SmModal open={open} onClose={() => !pending && onCancel()} labelledBy="sm-confirm-title" alert>
      <div className="sm-modal-head">
        <h3 id="sm-confirm-title" className="sm-modal-title">
          {title}
        </h3>
        <div className="sm-modal-desc">{message}</div>
      </div>
      <div className="sm-modal-actions">
        <button type="button" className="btn" disabled={pending} onClick={onCancel}>
          {cancelText}
        </button>
        <button
          type="button"
          className={danger ? "btn danger" : "btn primary"}
          disabled={pending}
          onClick={onConfirm}
        >
          {pending ? "处理中…" : confirmText}
        </button>
      </div>
    </SmModal>
  );
}

/* ---------------- 首选终端设置（B3） ---------------- */

export const TERMINAL_OPTIONS: ReadonlyArray<{ value: string; label: string; hint: string }> = [
  { value: "", label: "自动选择", hint: "由系统默认终端拉起（Windows 通常为 Windows Terminal 或 cmd）" },
  { value: "wt", label: "Windows Terminal", hint: "使用 wt.exe 在新标签页 / 新窗口中恢复会话" },
  { value: "powershell", label: "PowerShell", hint: "使用 Windows PowerShell / PowerShell 7 窗口恢复" },
  { value: "cmd", label: "命令提示符（cmd）", hint: "使用传统 cmd.exe 窗口恢复" },
];

export interface SessionTerminalSettingsDialogProps {
  open: boolean;
  onClose: () => void;
  /** 当前已保存值："" 自动 / wt / powershell / cmd。 */
  value: string;
  saving: boolean;
  error: string | null;
  onSave: (value: string) => void;
}

export function SessionTerminalSettingsDialog({
  open,
  onClose,
  value,
  saving,
  error,
  onSave,
}: SessionTerminalSettingsDialogProps) {
  const [draft, setDraft] = useState(value);

  // 每次打开时用已保存值初始化草稿（关闭后未保存的选择不保留）。
  useEffect(() => {
    if (open) setDraft(value || "");
  }, [open, value]);

  return (
    <SmModal open={open} onClose={() => !saving && onClose()} labelledBy="sm-terminal-title" width={460}>
      <div className="sm-modal-head">
        <h3 id="sm-terminal-title" className="sm-modal-title">首选终端</h3>
        <p className="sm-modal-desc">
          桌面端「终端续跑」时优先使用的终端。设置保存在本机，仅影响一键拉起；Web / 演示环境仍可复制恢复命令手动粘贴。
        </p>
      </div>

      <div className="sm-terminal-options" role="radiogroup" aria-label="首选终端">
        {TERMINAL_OPTIONS.map((option) => {
          const active = draft === option.value;
          return (
            <label
              key={option.value || "auto"}
              className={`sm-terminal-option${active ? " is-active" : ""}`}
            >
              <input
                type="radio"
                name="preferred-terminal"
                value={option.value}
                checked={active}
                disabled={saving}
                onChange={() => setDraft(option.value)}
              />
              <span className="sm-terminal-option-text">
                <span className="sm-terminal-option-label">{option.label}</span>
                <span className="sm-terminal-option-hint">{option.hint}</span>
              </span>
            </label>
          );
        })}
      </div>

      {error ? <p className="sm-modal-desc sm-index-error">保存失败：{error}</p> : null}

      <div className="sm-modal-actions">
        <button type="button" className="btn" disabled={saving} onClick={onClose}>
          取消
        </button>
        <button
          type="button"
          className="btn primary"
          disabled={saving}
          onClick={() => onSave(draft)}
        >
          {saving ? "保存中…" : "保存"}
        </button>
      </div>
    </SmModal>
  );
}

/* ---------------- 正文搜索索引 ---------------- */

export interface SessionIndexDialogProps {
  open: boolean;
  onClose: () => void;
  status: AgentSessionIndexStatus | null;
  syncing: boolean;
  clearing: boolean;
  error: string | null;
  onSync: () => void;
  onClear: () => void;
}

export function SessionIndexDialog({
  open,
  onClose,
  status,
  syncing,
  clearing,
  error,
  onSync,
  onClear,
}: SessionIndexDialogProps) {
  const indexed = status?.indexed ?? 0;
  const total = status?.total ?? 0;
  const pct = total > 0 ? Math.min(100, Math.round((indexed / total) * 100)) : 0;
  const active = syncing || status?.state === "indexing" || status?.state === "running";

  return (
    <SmModal open={open} onClose={onClose} labelledBy="sm-index-title" width={460}>
      <div className="sm-modal-head">
        <h3 id="sm-index-title" className="sm-modal-title">
          正文搜索索引
        </h3>
        <p className="sm-modal-desc">
          索引会扫描本机各 Agent 会话的消息正文，用于「正文搜索」。索引只保存在本地，清除不会删除任何会话文件。
        </p>
      </div>

      <div className="sm-index-status">
        <div className="sm-index-progress" aria-hidden="true">
          <div className="sm-index-progress-bar" style={{ width: `${active ? Math.max(pct, 6) : pct}%` }} />
        </div>
        <div className="sm-index-meta">
          <span>
            {active ? "正在建立索引" : status?.state === "error" ? "索引异常" : "索引状态"}：
            {indexed}
            {total > 0 ? ` / ${total}` : ""} 个文件
          </span>
          {status?.lastSyncAt ? (
            <span className="tiny">最近同步：{new Date(status.lastSyncAt).toLocaleString("zh-CN")}</span>
          ) : null}
        </div>
      </div>

      {error ? <p className="sm-modal-desc sm-index-error">索引操作失败：{error}</p> : null}
      {status?.error && !error ? <p className="sm-modal-desc sm-index-error">{status.error}</p> : null}

      <div className="sm-modal-actions">
        <button type="button" className="btn" disabled={clearing || active} onClick={onClear}>
          {clearing ? "清除中…" : "清除索引"}
        </button>
        <span className="sm-grow" />
        <button type="button" className="btn" onClick={onClose}>关闭</button>
        <button type="button" className="btn primary" disabled={active || clearing} onClick={onSync}>
          {active ? "同步中…" : "立即同步索引"}
        </button>
      </div>
    </SmModal>
  );
}
