// 「Agent 会话」tab —— 左侧会话列表：搜索框、provider 筛选 chips、分组会话按钮。
// 从 AgentSessionsTab.tsx 纯搬移；列表数据与回调由容器传入。
//
// 两种视图：按 Provider 分组（既有）/ 按项目跨账本分组（平台会话 × Agent 会话，
// 分组口径由 core `merge_project_groups` 下沉，前端只做展示）。

import { useRef, useState } from "react";
import { Chip, EmptyState, Icon } from "../../ui";
import { cn } from "@/lib/utils";
import { ALL_PROVIDERS, type ProviderCount, type SessionGroup } from "./filter";
import { basenameOfPath, formatRelativeTime, formatTokenCount, providerLabel, resumeCommandFor } from "./format";
import { ContentSearchSection, ContentSearchToggle, type ContentSearchState } from "./ContentSearchSection";
import type {
  AgentProjectGroup,
  AgentSessionContentHit,
  AgentSessionMeta,
  AgentSessionProviderInfo,
} from "@/lib/api/agent-sessions";

/** 会话唯一键：provider + 源路径（缺省回退 sessionId）；容器选中态与列表 key 共用。 */
export function sessionKey(session: AgentSessionMeta): string {
  return `${session.providerId}::${session.sourcePath ?? session.sessionId}`;
}

type ListViewMode = "byProvider" | "byProject";

export interface SessionListPaneProps {
  sessions: AgentSessionMeta[];
  providers: AgentSessionProviderInfo[];
  /** 跨账本项目分组（平台会话 × Agent 会话）；后端未给时为空。 */
  projectGroups: AgentProjectGroup[];
  listLoading: boolean;
  listError: string | null;
  /** 平台账本读取降级提示（未登录 / db 不可读已扫描）；不阻断 Agent 列表。 */
  ledgerWarning: string | null;
  query: string;
  providerFilter: string;
  providerCounts: ProviderCount[];
  filteredSessions: AgentSessionMeta[];
  groups: SessionGroup[];
  viewMode: ListViewMode;
  onViewModeChange: (mode: ListViewMode) => void;
  selectedKey: string;
  onQueryChange: (value: string) => void;
  onProviderFilterChange: (value: string) => void;
  onSelect: (session: AgentSessionMeta) => void;
  onReload: () => void;
  /** 空态「清除搜索与筛选」：状态由父组件持有，通过回调上抛，保持单一数据源。 */
  onClearFilters?: () => void;
  /** D3.1 跨会话正文搜索状态与回调（面板内联展开，不遮挡既有列表/筛选）；可选，便于独立渲染本组件的旧测试。 */
  contentSearch?: ContentSearchState;
  onContentQueryChange?: (value: string) => void;
  onContentSubmit?: () => void;
  onContentToggle?: () => void;
  onContentSelectHit?: (hit: AgentSessionContentHit) => void;
}

const DEFAULT_CONTENT_SEARCH: ContentSearchState = {
  active: false,
  query: "",
  loading: false,
  error: null,
  payload: null,
  selectedKey: "",
};

/** Agent 会话行（两种视图复用）；可选中打开右侧消息阅读区。 */
function AgentSessionRow({
  session,
  providers,
  active,
  onSelect,
}: {
  session: AgentSessionMeta;
  providers: AgentSessionProviderInfo[];
  active: boolean;
  onSelect: (session: AgentSessionMeta) => void;
}) {
  return (
    <button
      type="button"
      data-role="agent-session-row"
      data-active={active ? "true" : undefined}
      aria-current={active ? "true" : undefined}
      onClick={() => onSelect(session)}
      className="as-session-row"
    >
      <div className="as-row-head">
        <span className="as-row-title as-wrap">{session.title || session.sessionId}</span>
        {active ? <Icon name="check" size={12} className="as-row-active-mark" /> : null}
        <span className="tiny as-row-time">{formatRelativeTime(session.lastActiveAt)}</span>
      </div>
      <div className="tiny as-row-project" title={session.projectDir ?? session.sourcePath}>
        {session.projectDir
          ? basenameOfPath(session.projectDir)
          : basenameOfPath(session.sourcePath) || session.sessionId}
      </div>
      <div className="as-row-meta">
        <span
          data-role="agent-session-provider"
          data-provider={session.providerId}
          style={{ display: "inline-flex" }}
        >
          <Chip info className="chip-count">
            {providerLabel(session.providerId, providers)}
          </Chip>
        </span>
        {session.model ? (
          <span
            className="chip outline mono"
            data-role="agent-session-model"
            title={`会话模型：${session.model}`}
          >
            {session.model}
          </span>
        ) : null}
        {typeof session.messageCount === "number" ? (
          <span className="tiny v20-num">{session.messageCount} 条消息</span>
        ) : null}
        {session.usage ? (
          <span
            className="tiny v20-num"
            data-role="agent-session-tokens"
            title={`Token 汇总：输入 ${session.usage.inputTokens} / 输出 ${session.usage.outputTokens} / 缓存读 ${session.usage.cacheReadTokens} / 缓存写 ${session.usage.cacheWriteTokens}`}
          >
            {formatTokenCount(session.usage.totalTokens)} tok
          </span>
        ) : null}
      </div>
    </button>
  );
}

/** 平台（WorkBuddy 客户端）会话行：只读展示，不打开 Agent 消息阅读区。 */
function PlatformSessionRow({ session }: { session: AgentSessionMeta }) {
  return (
    <div
      data-role="agent-project-platform-row"
      data-provider={session.providerId}
      style={{
        width: "100%",
        display: "flex",
        flexDirection: "column",
        gap: 4,
        padding: "8px 10px",
        borderRadius: 10,
        border: "1px dashed var(--border)",
        background: "var(--background)",
        fontFamily: "inherit",
        color: "var(--foreground)",
      }}
    >
      <div style={{ display: "flex", justifyContent: "space-between", gap: 8, alignItems: "baseline" }}>
        <span
          style={{
            fontSize: 12.6,
            fontWeight: 600,
            overflow: "hidden",
            textOverflow: "ellipsis",
            whiteSpace: "nowrap",
          }}
        >
          {session.title || session.sessionId}
        </span>
        <span className="tiny" style={{ flexShrink: 0 }}>
          {formatRelativeTime(session.lastActiveAt)}
        </span>
      </div>
      <div style={{ display: "flex", gap: 6, alignItems: "center", flexWrap: "wrap" }}>
        <Chip outline className="chip-count">账号</Chip>
        {session.hasHistory === false ? <span className="tiny">无历史正文</span> : null}
      </div>
    </div>
  );
}

/** 单个跨账本项目分组：平台会话 + Agent 会话；可展开 / 收起。 */
function ProjectGroupBlock({
  group,
  providers,
  selectedKey,
  onSelect,
}: {
  group: AgentProjectGroup;
  providers: AgentSessionProviderInfo[];
  selectedKey: string;
  onSelect: (session: AgentSessionMeta) => void;
}) {
  const [expanded, setExpanded] = useState(true);
  const resumeableCount = group.agentSessions.filter((s) => resumeCommandFor(s) !== null).length;

  return (
    <article data-role="agent-project-group" data-project={group.projectKey}>
      <div
        style={{
          display: "flex",
          gap: 8,
          alignItems: "center",
          padding: "8px 10px",
          borderRadius: 10,
          border: "1px solid var(--border)",
          background: "var(--card-2)",
        }}
      >
        <button
          type="button"
          onClick={() => setExpanded((value) => !value)}
          aria-label={expanded ? "收起项目分组" : "展开项目分组"}
          style={{ display: "inline-flex", padding: 2, cursor: "pointer" }}
        >
          <Icon name={expanded ? "chevronDown" : "chevronRight"} size={13} />
        </button>
        <div style={{ minWidth: 0, flex: 1 }}>
          <div className="as-wrap" style={{ fontSize: 12.6, fontWeight: 650 }} title={group.projectDir}>
            {basenameOfPath(group.projectDir) || group.projectDir}
          </div>
          <div className="tiny as-wrap">{group.projectDir}</div>
        </div>
        <div style={{ display: "flex", gap: 6, alignItems: "center", flexWrap: "wrap", flexShrink: 0 }}>
          <span className="chip outline" data-role="agent-project-platform-count">
            账号 {group.counts.platform}
          </span>
          <span className="chip outline" data-role="agent-project-agent-count">
            本机 {group.counts.agent}
          </span>
          {group.continuity.resumeable ? (
            <span className="chip info" data-role="agent-project-resumeable">
              可续跑 {resumeableCount}
            </span>
          ) : null}
          {group.continuity.platformOnly ? (
            <span className="chip outline" data-role="agent-project-platform-only">
              仅账号
            </span>
          ) : null}
          {group.providers.map((providerId) => (
            <Chip key={providerId} info className="chip-count">
              {providerLabel(providerId, providers)}
            </Chip>
          ))}
        </div>
      </div>

      {expanded ? (
        <div style={{ display: "flex", flexDirection: "column", gap: 6, padding: "6px 2px 0" }}>
          {group.platformSessions.map((session) => (
            <PlatformSessionRow key={`platform::${session.sessionId}`} session={session} />
          ))}
          {group.agentSessions.map((session) => (
            <AgentSessionRow
              key={sessionKey(session)}
              session={session}
              providers={providers}
              active={sessionKey(session) === selectedKey}
              onSelect={onSelect}
            />
          ))}
        </div>
      ) : null}
    </article>
  );
}

export function SessionListPane({
  sessions,
  providers,
  projectGroups,
  listLoading,
  listError,
  ledgerWarning,
  query,
  providerFilter,
  providerCounts,
  filteredSessions,
  groups,
  viewMode,
  onViewModeChange,
  selectedKey,
  onQueryChange,
  onProviderFilterChange,
  onSelect,
  onReload,
  onClearFilters = () => {},
  contentSearch = DEFAULT_CONTENT_SEARCH,
  onContentQueryChange = () => {},
  onContentSubmit = () => {},
  onContentToggle = () => {},
  onContentSelectHit = () => {},
}: SessionListPaneProps) {
  // 元数据搜索输入框：清除按钮点击后回焦；正文搜索开关：面板 Esc 关闭后还原焦点。
  const searchInputRef = useRef<HTMLInputElement | null>(null);
  const contentToggleRef = useRef<HTMLButtonElement | null>(null);

  return (
    <section
      className="card as-list-pane"
      style={{ flex: "1 1 340px", minWidth: 280, maxWidth: 430, display: "flex", flexDirection: "column" }}
    >
      <div className="card-head">
        <div>
          <h3>本地 Agent 会话</h3>
          <span className="card-sub">扫描本机各 Agent CLI / IDE 的会话记录（多 provider）</span>
        </div>
        <span className="grow" />
        <span className="chip outline" data-role="agent-sessions-readonly">仅读取本机会话文件</span>
        <button
          type="button"
          className="btn sm"
          onClick={onReload}
          disabled={listLoading}
          title="重新扫描"
        >
          <Icon name="refresh" size={12} />
          刷新
        </button>
      </div>

      <div style={{ padding: "0 14px 12px", display: "flex", flexDirection: "column", gap: 8 }}>
        <div style={{ display: "flex", gap: 8, alignItems: "center" }}>
          <div style={{ position: "relative", flex: 1, minWidth: 0 }}>
            <span
              style={{
                position: "absolute",
                left: 9,
                top: "50%",
                transform: "translateY(-50%)",
                color: "var(--muted-fg)",
                display: "inline-flex",
                pointerEvents: "none",
              }}
            >
              <Icon name="search" size={13} />
            </span>
            <input
              ref={searchInputRef}
              data-role="ag-sessions-search-input"
              value={query}
              onChange={(event) => onQueryChange(event.target.value)}
              onKeyDown={(event) => {
                // 有值时 Esc 清空并保持焦点；无值时不做事（不拦截，避免误关抽屉/页面）。
                if (event.key === "Escape" && query) {
                  event.preventDefault();
                  event.stopPropagation();
                  onQueryChange("");
                }
              }}
              placeholder="搜索标题 / 项目 / 路径 / sessionId"
              aria-label="搜索会话标题、项目或路径"
              style={{
                width: "100%",
                height: 30,
                borderRadius: 8,
                border: "1px solid var(--border)",
                background: "var(--background)",
                color: "var(--foreground)",
                padding: query ? "0 30px 0 28px" : "0 9px 0 28px",
                fontSize: 12.3,
                boxSizing: "border-box",
                fontFamily: "inherit",
              }}
            />
            {query ? (
              <button
                type="button"
                data-role="ag-sessions-search-clear"
                aria-label="清除会话搜索"
                title="清除会话搜索"
                onClick={() => {
                  onQueryChange("");
                  searchInputRef.current?.focus();
                }}
                style={{
                  position: "absolute",
                  right: 5,
                  top: "50%",
                  transform: "translateY(-50%)",
                  display: "inline-flex",
                  alignItems: "center",
                  justifyContent: "center",
                  width: 20,
                  height: 20,
                  padding: 0,
                  border: "none",
                  borderRadius: 6,
                  background: "transparent",
                  color: "var(--muted-fg)",
                  cursor: "pointer",
                }}
              >
                <Icon name="close" size={11} />
              </button>
            ) : null}
          </div>
          <span
            className="tiny v20-num"
            data-role="ag-sessions-result-count"
            aria-live="polite"
            title="当前过滤后会话数 / 全部会话数"
            style={{ flexShrink: 0, color: "var(--muted-fg)", whiteSpace: "nowrap" }}
          >
            {filteredSessions.length} / {sessions.length} 条会话
          </span>
        </div>

        <div style={{ display: "flex", flexWrap: "wrap", gap: 6 }}>
          <button
            type="button"
            className={cn("chip", viewMode === "byProvider" ? "info" : "outline")}
            onClick={() => onViewModeChange("byProvider")}
            style={{ cursor: "pointer", fontFamily: "inherit" }}
          >
            按 Provider
          </button>
          <button
            type="button"
            className={cn("chip", viewMode === "byProject" ? "info" : "outline")}
            onClick={() => onViewModeChange("byProject")}
            style={{ cursor: "pointer", fontFamily: "inherit" }}
          >
            按项目
          </button>
          <ContentSearchToggle
            active={contentSearch.active}
            onClick={onContentToggle}
            buttonRef={contentToggleRef}
          />
          <span className="grow" />
          {viewMode === "byProvider" ? (
            <>
              <button
                type="button"
                className={cn("chip", providerFilter === ALL_PROVIDERS ? "info" : "outline")}
                onClick={() => onProviderFilterChange(ALL_PROVIDERS)}
                style={{ cursor: "pointer", fontFamily: "inherit" }}
              >
                全部<span className="chip-count">{sessions.length}</span>
              </button>
              {providerCounts.map((item) => {
                // A2-19：后端登记但当前会话数为 0 的 provider chip 置灰禁用，避免点出空列表。
                const disabled = item.count === 0;
                return (
                  <button
                    key={item.providerId}
                    type="button"
                    className={cn("chip", providerFilter === item.providerId ? "info" : "outline")}
                    disabled={disabled}
                    aria-disabled={disabled}
                    title={disabled ? "当前没有该来源的会话" : undefined}
                    onClick={() => {
                      if (!disabled) onProviderFilterChange(item.providerId);
                    }}
                    style={{
                      cursor: disabled ? "not-allowed" : "pointer",
                      fontFamily: "inherit",
                      opacity: disabled ? 0.45 : 1,
                    }}
                  >
                    {item.label}
                    <span className="chip-count">{item.count}</span>
                  </button>
                );
              })}
            </>
          ) : null}
        </div>

        {contentSearch.active ? (
          <ContentSearchSection
            state={contentSearch}
            providers={providers}
            onQueryChange={onContentQueryChange}
            onSubmit={onContentSubmit}
            onClose={onContentToggle}
            onSelectHit={onContentSelectHit}
            toggleRef={contentToggleRef}
          />
        ) : null}

        {ledgerWarning ? (
          <div className="notice warn" data-role="agent-sessions-ledger-warning">
            {ledgerWarning}
          </div>
        ) : null}

        <div
          className="as-list-scroll"
          aria-busy={listLoading}
          style={{
            display: "flex",
            flexDirection: "column",
            gap: 6,
            maxHeight: "calc(100vh - 300px)",
            minHeight: 220,
            overflowY: "auto",
            paddingRight: 2,
          }}
        >
          {listLoading ? (
            <div className="as-list-skeleton" role="status" aria-label="正在扫描本地会话">
              {[0, 1, 2, 3].map((index) => (
                <div className="as-skeleton-row" key={index}>
                  <div className="v20-skeleton" style={{ height: 13, width: index === 0 ? "58%" : "46%" }} />
                  <div className="v20-skeleton" style={{ height: 11, width: index === 0 ? "82%" : "70%" }} />
                  <div className="v20-skeleton" style={{ height: 10, width: "38%" }} />
                </div>
              ))}
            </div>
          ) : listError ? (
            <div className="notice warn">
              <b>会话列表加载失败</b>
              <div style={{ margin: "6px 0 8px" }}>{listError}</div>
              <button type="button" className="btn sm primary" onClick={onReload}>
                <Icon name="refresh" size={12} />
                重试
              </button>
            </div>
          ) : viewMode === "byProject" ? (
            projectGroups.length === 0 ? (
              <EmptyState
                icon="message"
                title="暂无项目分组"
                desc="确认本机已产生会话记录；点击刷新重新扫描。"
                action={
                  <button type="button" className="btn sm primary" onClick={onReload}>
                    <Icon name="refresh" size={12} />
                    重新扫描
                  </button>
                }
              />
            ) : (
              projectGroups.map((group) => (
                <ProjectGroupBlock
                  key={group.projectKey}
                  group={group}
                  providers={providers}
                  selectedKey={selectedKey}
                  onSelect={onSelect}
                />
              ))
            )
          ) : sessions.length === 0 ? (
            <EmptyState
              icon="message"
              title="未扫描到本地会话"
              desc="确认已在本机安装对应 Agent CLI / IDE 并产生过会话记录；点击刷新重新扫描。"
              action={
                <button type="button" className="btn sm primary" onClick={onReload}>
                  <Icon name="refresh" size={12} />
                  重新扫描
                </button>
              }
            />
          ) : filteredSessions.length === 0 ? (
            <div className="notice" data-role="ag-sessions-empty">
              <div>没有匹配「{query}」的会话，试试更换关键词或切换 provider。</div>
              <div style={{ display: "flex", gap: 8, flexWrap: "wrap", marginTop: 8 }}>
                <button
                  type="button"
                  className="btn sm primary"
                  data-role="ag-sessions-empty-clear"
                  onClick={onClearFilters}
                >
                  清除搜索与筛选
                </button>
                {providerFilter !== ALL_PROVIDERS ? (
                  <button
                    type="button"
                    className="btn sm"
                    data-role="ag-sessions-empty-all-providers"
                    onClick={() => onProviderFilterChange(ALL_PROVIDERS)}
                  >
                    切换到全部来源
                  </button>
                ) : null}
              </div>
            </div>
          ) : (
            groups.map((group) => (
              <div key={group.providerId} style={{ display: "flex", flexDirection: "column", gap: 6 }}>
                {groups.length > 1 ? (
                  <div className="tiny" style={{ fontWeight: 650, color: "var(--muted-fg)", padding: "4px 2px 0" }}>
                    {group.label}
                  </div>
                ) : null}
                {group.sessions.map((session) => (
                  <AgentSessionRow
                    key={sessionKey(session)}
                    session={session}
                    providers={providers}
                    active={sessionKey(session) === selectedKey}
                    onSelect={onSelect}
                  />
                ))}
              </div>
            ))
          )}
        </div>
      </div>
    </section>
  );
}
