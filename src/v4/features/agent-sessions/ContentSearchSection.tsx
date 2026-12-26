// D3.1 跨会话正文搜索面板（左栏内联展开，不遮挡既有元数据搜索 / 筛选 / 刷新 / 导出）。
// 状态由 AgentSessionsTab 容器持有（请求竞态、跳转选中）；本组件只负责渲染与回调。
// 结果按会话聚合（后端已聚合），点击命中跳转到该会话详情；loading / 失败 / 诚实空态齐全。

import { useEffect, useRef, type Ref, type RefObject } from "react";
import { Chip, Icon } from "../../ui";
import { cn } from "@/lib/utils";
import type {
  AgentSessionContentHit,
  AgentSessionContentSearchPayload,
  AgentSessionProviderInfo,
} from "@/lib/api/agent-sessions";
import { providerLabel } from "./format";
import {
  contentHitKey,
  contentSearchEmptyText,
  contentSearchSummary,
  snippetPreview,
} from "./content-search";

/** 容器下发的正文搜索状态。 */
export interface ContentSearchState {
  active: boolean;
  query: string;
  loading: boolean;
  error: string | null;
  payload: AgentSessionContentSearchPayload | null;
  /** 当前选中会话键（与 SessionListPane.sessionKey 同口径），用于高亮命中行。 */
  selectedKey: string;
}

interface ContentSearchSectionProps {
  state: ContentSearchState;
  providers: AgentSessionProviderInfo[];
  onQueryChange: (value: string) => void;
  onSubmit: () => void;
  onClose: () => void;
  onSelectHit: (hit: AgentSessionContentHit) => void;
  /** 工具栏开关按钮 ref：Esc 关闭面板后把焦点还给它；直接渲染本组件时可缺省（空值保护）。 */
  toggleRef?: RefObject<HTMLButtonElement | null>;
}

function ContentHitButton({
  hit,
  providers,
  active,
  onSelect,
}: {
  hit: AgentSessionContentHit;
  providers: AgentSessionProviderInfo[];
  active: boolean;
  onSelect: (hit: AgentSessionContentHit) => void;
}) {
  const snippet = hit.snippets && hit.snippets.length > 0 ? hit.snippets[0].text : "";
  return (
    <button
      type="button"
      data-role="agent-content-search-hit"
      data-provider={hit.providerId}
      data-session-id={hit.sessionId}
      onClick={() => onSelect(hit)}
      title="点击在右侧打开该会话"
      style={{
        textAlign: "left",
        width: "100%",
        display: "flex",
        flexDirection: "column",
        gap: 4,
        padding: "8px 10px",
        borderRadius: 10,
        border: `1px solid ${active ? "var(--primary)" : "var(--border)"}`,
        background: active ? "color-mix(in oklch, var(--primary) 10%, var(--card-2))" : "var(--card-2)",
        cursor: "pointer",
        fontFamily: "inherit",
        color: "var(--foreground)",
      }}
    >
      <div style={{ display: "flex", justifyContent: "space-between", gap: 8, alignItems: "baseline" }}>
        <span
          style={{
            fontSize: 12.4,
            fontWeight: 650,
            overflow: "hidden",
            textOverflow: "ellipsis",
            whiteSpace: "nowrap",
          }}
        >
          {hit.title || hit.sessionId}
        </span>
        <Chip info className="chip-count">
          {providerLabel(hit.providerId, providers)}
        </Chip>
      </div>
      <div className="tiny" style={{ color: "var(--muted-fg)" }}>
        {hit.matchCount} 处命中
        {hit.snippets && hit.snippets.length > 0 && hit.snippets[0].role
          ? ` · 首条来自${hit.snippets[0].role === "user" ? "用户" : hit.snippets[0].role === "assistant" ? "助手" : "消息"}`
          : ""}
      </div>
      {snippet ? (
        <div
          className="tiny"
          style={{
            color: "var(--foreground)",
            opacity: 0.85,
            overflow: "hidden",
            textOverflow: "ellipsis",
            display: "-webkit-box",
            WebkitLineClamp: 2,
            WebkitBoxOrient: "vertical",
          }}
        >
          {snippetPreview(snippet)}
        </div>
      ) : null}
    </button>
  );
}

export function ContentSearchSection({
  state,
  providers,
  onQueryChange,
  onSubmit,
  onClose,
  onSelectHit,
  toggleRef,
}: ContentSearchSectionProps) {
  const { query, loading, error, payload, selectedKey } = state;
  const hasQuery = query.trim().length > 0;
  const inputRef = useRef<HTMLInputElement | null>(null);
  const summary = contentSearchSummary(payload);

  // 面板随开关挂载即自动聚焦输入框（JSDOM/RTL 下 effect 可测）；关闭后组件卸载。
  useEffect(() => {
    inputRef.current?.focus();
  }, []);

  // v19：面板打开期间 Esc 始终关闭并还焦开关 —— 即使点过「搜索」后按钮禁用导致焦点落到 body。
  // 若其上还有抽屉/命令面板打开，则让它们先处理自己的 Esc。
  useEffect(() => {
    function onKey(event: KeyboardEvent) {
      if (event.key !== "Escape") return;
      if (document.querySelector(".drawer-overlay, .palette-overlay")) return;
      event.preventDefault();
      event.stopPropagation();
      onClose();
      toggleRef?.current?.focus();
    }
    document.addEventListener("keydown", onKey, true);
    return () => document.removeEventListener("keydown", onKey, true);
  }, [onClose, toggleRef]);

  return (
    <div
      role="search"
      id="agent-content-search-panel"
      aria-label="跨会话正文搜索"
      data-role="agent-content-search"
      style={{
        border: "1px solid var(--border)",
        borderRadius: 10,
        background: "var(--card-2)",
        padding: 8,
        display: "flex",
        flexDirection: "column",
        gap: 8,
      }}
    >
      <div style={{ display: "flex", gap: 6, alignItems: "center" }}>
        <div style={{ position: "relative", flex: 1 }}>
          <span
            style={{
              position: "absolute",
              left: 9,
              top: "50%",
              transform: "translateY(-50%)",
              color: "var(--muted-fg)",
              display: "inline-flex",
            }}
          >
            <Icon name="search" size={13} />
          </span>
          <input
            ref={inputRef}
            value={query}
            onChange={(event) => onQueryChange(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "Enter" && !loading && hasQuery) onSubmit();
            }}
            placeholder="搜索会话正文（标题之外的消息内容）"
            aria-label="搜索会话正文"
            data-role="agent-content-search-input"
            style={{
              width: "100%",
              height: 30,
              borderRadius: 8,
              border: "1px solid var(--border)",
              background: "var(--background)",
              color: "var(--foreground)",
              padding: "0 9px 0 28px",
              fontSize: 12.3,
              boxSizing: "border-box",
              fontFamily: "inherit",
            }}
          />
        </div>
        <button
          type="button"
          className="btn sm primary"
          onClick={onSubmit}
          disabled={loading || !hasQuery}
          data-role="agent-content-search-submit"
        >
          {loading ? "搜索中…" : "搜索"}
        </button>
        <button
          type="button"
          className="btn sm ghost"
          onClick={onClose}
          aria-label="关闭正文搜索"
          title="关闭正文搜索"
          data-role="agent-content-search-close"
        >
          <Icon name="close" size={12} />
        </button>
      </div>

      {summary ? (
        <div
          className="tiny"
          data-role="agent-content-search-summary"
          aria-live="polite"
          style={{ color: "var(--muted-fg)", padding: "0 2px" }}
        >
          {summary.sessions} 个会话 · {summary.matches} 处命中
        </div>
      ) : null}

      <div
        data-role="agent-content-search-results"
        style={{ display: "flex", flexDirection: "column", gap: 6, maxHeight: 220, overflowY: "auto" }}
      >
        {loading ? (
          <div className="tiny" data-role="agent-content-search-loading" style={{ padding: "10px 4px" }}>
            正在检索会话正文（实时解析，大库可能稍慢）…
          </div>
        ) : error ? (
          <div className="notice warn" data-role="agent-content-search-error">
            <b>正文搜索失败</b>
            <div style={{ margin: "6px 0 8px" }}>{error}</div>
            <button type="button" className="btn sm primary" onClick={onSubmit}>
              <Icon name="refresh" size={12} />
              重试
            </button>
          </div>
        ) : payload ? (
          payload.hits.length === 0 ? (
            <div className="notice" data-role="agent-content-search-empty">
              {contentSearchEmptyText(payload.query, payload.scannedFiles ?? 0)}
            </div>
          ) : (
            payload.hits.map((hit) => (
              <ContentHitButton
                key={contentHitKey(hit)}
                hit={hit}
                providers={providers}
                active={contentHitKey(hit) === selectedKey}
                onSelect={onSelectHit}
              />
            ))
          )
        ) : (
          <div className="tiny" data-role="agent-content-search-hint" style={{ padding: "4px 2px" }}>
            输入关键词后回车或点「搜索」；结果按会话聚合，点击命中可跳转到该会话。
          </div>
        )}
      </div>
    </div>
  );
}

/** 工具栏「搜正文」开关按钮（始终可见，不受按 Provider / 按项目视图切换影响）。 */
export function ContentSearchToggle({
  active,
  onClick,
  buttonRef,
}: {
  active: boolean;
  onClick: () => void;
  /** 供面板 Esc 关闭后还原焦点；由 SessionListPane 持有并同时传给面板。 */
  buttonRef?: Ref<HTMLButtonElement>;
}) {
  return (
    <button
      type="button"
      ref={buttonRef}
      className={cn("chip", active ? "info" : "outline")}
      aria-pressed={active}
      aria-expanded={active}
      aria-controls="agent-content-search-panel"
      onClick={onClick}
      data-role="agent-content-search-toggle"
      title="跨会话搜索消息正文（实时解析本机会话文件）"
      style={{ cursor: "pointer", fontFamily: "inherit", display: "inline-flex", alignItems: "center", gap: 4 }}
    >
      <Icon name="search" size={11} />
      搜正文
    </button>
  );
}
