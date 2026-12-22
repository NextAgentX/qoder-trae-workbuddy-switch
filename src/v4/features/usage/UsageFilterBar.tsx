// 用量总览 tab —— 顶部工具栏：时间范围 / Agent / 供应商 / 模型筛选 + 定价管理 / 同步。
// 从 UsageStatsTab.tsx 纯搬移；props 显式传入，行为与 DOM 结构保持原样。

import type { CSSProperties } from "react";

import { Icon } from "../../ui";
import { RANGE_OPTIONS, appTypeLabel, formatDateTime, type RangeKey } from "./format";
import type { UsageStatsOverview } from "@/lib/api/usage-stats";

export const selectStyle: CSSProperties = {
  height: 30,
  fontSize: 12,
  borderRadius: 8,
  border: "1px solid var(--border)",
  background: "var(--card-2)",
  color: "var(--foreground)",
  padding: "0 8px",
  maxWidth: 190,
};

export interface UsageFilterBarProps {
  range: RangeKey;
  appType: string;
  providerName: string;
  model: string;
  appTypeOptions: string[];
  providerOptions: string[];
  modelOptions: string[];
  lastSync: UsageStatsOverview["lastSync"] | undefined;
  syncing: boolean;
  onRangeChange: (value: RangeKey) => void;
  onAppTypeChange: (value: string) => void;
  onProviderChange: (value: string) => void;
  onModelChange: (value: string) => void;
  onOpenPricing: () => void;
  onSync: () => void;
  realtimePaused: boolean;
  onToggleRealtime: () => void;
}

export function UsageFilterBar({
  range,
  appType,
  providerName,
  model,
  appTypeOptions,
  providerOptions,
  modelOptions,
  lastSync,
  syncing,
  onRangeChange,
  onAppTypeChange,
  onProviderChange,
  onModelChange,
  onOpenPricing,
  onSync,
  realtimePaused,
  onToggleRealtime,
}: UsageFilterBarProps) {
  return (
    <section className="card" style={{ padding: 12 }}>
      <div className="toolbar" style={{ marginBottom: 0, flexWrap: "wrap", gap: 8 }}>
        <select
          aria-label="时间范围"
          value={range}
          onChange={(e) => onRangeChange(e.target.value as RangeKey)}
          style={selectStyle}
        >
          {RANGE_OPTIONS.map((opt) => (
            <option key={opt.value} value={opt.value}>
              {opt.label}
            </option>
          ))}
        </select>
        <select
          aria-label="Agent 筛选"
          value={appType}
          onChange={(e) => onAppTypeChange(e.target.value)}
          style={selectStyle}
        >
          <option value="">全部 Agent</option>
          {appTypeOptions.map((t) => (
            <option key={t} value={t}>
              {appTypeLabel(t)}
            </option>
          ))}
        </select>
        <select
          aria-label="供应商筛选"
          value={providerName}
          onChange={(e) => onProviderChange(e.target.value)}
          style={selectStyle}
        >
          <option value="">全部供应商</option>
          {providerOptions.map((name) => (
            <option key={name} value={name}>
              {name}
            </option>
          ))}
        </select>
        <select
          aria-label="模型筛选"
          value={model}
          onChange={(e) => onModelChange(e.target.value)}
          style={selectStyle}
        >
          <option value="">全部模型</option>
          {modelOptions.map((m) => (
            <option key={m} value={m}>
              {m}
            </option>
          ))}
        </select>
        <span className="grow" />
        <button
          type="button"
          className={`btn sm ${realtimePaused ? "outline" : ""}`}
          onClick={onToggleRealtime}
          title={realtimePaused ? "恢复事件与轮询自动刷新" : "暂停事件与轮询自动刷新"}
          data-role="usage-realtime-toggle"
        >
          <Icon name={realtimePaused ? "clock" : "refresh"} size={13} />
          {realtimePaused ? "实时已暂停" : "实时"}
        </button>
        <button type="button" className="btn sm" onClick={onOpenPricing}>
          <Icon name="settings2" size={13} />
          定价管理
        </button>
        <button type="button" className="btn sm primary" onClick={onSync} disabled={syncing}>
          <Icon name="refresh" size={13} />
          {syncing ? "同步中…" : "同步会话日志"}
        </button>
      </div>
      <div className="tiny" style={{ marginTop: 8, color: "var(--muted-fg)" }}>
        {lastSync
          ? `最近同步：${formatDateTime(lastSync)}`
          : "尚未同步会话日志：点击「同步会话日志」导入本机 Claude Code / Codex / Gemini CLI / OpenCode 会话记录。"}
      </div>
    </section>
  );
}
