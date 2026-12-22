// 用量总览 tab —— overview 加载失败重试条与「当前范围暂无用量数据」空态引导。
// 从 UsageStatsTab.tsx 纯搬移；是否展示由容器按原条件计算后挂载。

import { EmptyState, Icon } from "../../ui";

export function OverviewErrorBanner({ error, onRetry }: { error: string; onRetry: () => void }) {
  return (
    <div className="notice bad" style={{ display: "flex", alignItems: "center", gap: 10 }}>
      <Icon name="alert" size={15} />
      <span style={{ flex: 1 }}>用量数据加载失败：{error}</span>
      <button type="button" className="btn sm" onClick={onRetry}>
        重试
      </button>
    </div>
  );
}

export function OverviewEmptyGuide({ syncing, onSync }: { syncing: boolean; onSync: () => void }) {
  return (
    <section className="card">
      <EmptyState
        icon="database"
        title="当前范围暂无用量数据"
        desc="同步本机 Claude Code（~/.claude/projects）、Codex（~/.codex/sessions）、Gemini CLI（~/.gemini/tmp）或 OpenCode（~/.local/share/opencode）会话日志后，这里会展示请求数、成本与趋势。"
        action={
          <button type="button" className="btn sm" onClick={onSync} disabled={syncing}>
            <Icon name="refresh" size={13} />
            {syncing ? "同步中…" : "立即同步"}
          </button>
        }
      />
    </section>
  );
}
